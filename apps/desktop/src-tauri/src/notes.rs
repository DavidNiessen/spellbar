//! Notes in the desktop app (NOTE-1): the notes folder followed on disk, the note windows and
//! what they ask of the main process.
//!
//! Note windows are small, decorated, floating windows (`notes.html`). The first is labelled
//! `notes` and is the one Open Notes, New Note and the bar reuse; "Open in New Window" adds
//! `notes-2`, `notes-3`… Each window tells which note it shows ([`notes_showing`]), so opening
//! that note again brings its window forward, and pinning it keeps every window showing it
//! above other windows. Saves come from the windows, debounced; a change on disk reaches
//! every window as [`NotesChanged`], and each decides whether to reload or keep its unsaved
//! text.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use spellbar_builtins::notes::{self, Changes, Library, NoteFile, NoteSummary, Notes, NotesHost};
use spellbar_config::{FileWatch, UserFile};
use spellbar_core::SearchEngine;
use spellbar_platform::clipboard::Contents;
use tauri::{
    AppHandle, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_dialog::DialogExt as _;
use tauri_specta::Event as _;

use crate::error::CommandError;
use crate::output::Output;
use crate::state::AppState;

/// Label of the first note window; others add a number.
pub const LABEL: &str = "notes";
/// The file in the data folder that remembers pinned notes.
const PINS_FILE: &str = "notes.json";
const WIDTH: f64 = 680.0;
const HEIGHT: f64 = 540.0;
const MIN_WIDTH: f64 = 300.0;
const MIN_HEIGHT: f64 = 220.0;
/// How far each new window sits from the one before.
const CASCADE: f64 = 28.0;

/// Notes changed, in a window or on disk.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct NotesChanged {
    /// Notes that are new or whose text changed.
    pub changed: Vec<String>,
    /// Notes that are gone (deleted, or renamed to one in `changed`).
    pub removed: Vec<String>,
}

/// The window should show the note [`notes_take_target`] answers.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct ShowNote;

/// A note found by search, with the line that matched.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct NoteHit {
    /// The note.
    pub note: NoteSummary,
    /// The line holding the words, when they are not in the title.
    pub line: Option<String>,
}

/// How a note is copied or exported.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum NoteFormat {
    /// The Markdown itself.
    Markdown,
    /// HTML, with plain text beside it on the clipboard.
    Html,
    /// Plain text without Markdown marks.
    Plain,
}

/// The notes, their folder watch and the windows' state.
pub struct NotesRuntime {
    /// The notes.
    pub notes: Arc<Notes>,
    watch: Mutex<Option<FileWatch>>,
}

impl std::fmt::Debug for NotesRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NotesRuntime").finish_non_exhaustive()
    }
}

#[derive(Debug, Default)]
struct Windows {
    /// Notes the windows are to show next, by window label.
    targets: HashMap<String, Option<String>>,
    /// The note each window shows, by label.
    showing: HashMap<String, String>,
    /// The note shown last in any window, for Open Notes.
    last: Option<String>,
}

static WINDOWS: Mutex<Option<Windows>> = Mutex::new(None);

fn with_windows<T>(change: impl FnOnce(&mut Windows) -> T) -> T {
    let mut guard = WINDOWS.lock().unwrap_or_else(PoisonError::into_inner);
    change(guard.get_or_insert_with(Windows::default))
}

/// The notes folder the settings name: `[notes] folder`, else the data folder's `notes`.
pub fn folder_of(setting: &str) -> PathBuf {
    let setting = setting.trim();
    if setting.is_empty() {
        return crate::paths::data_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("notes");
    }
    spellbar_builtins::general::expand_root(setting, std::env::home_dir().as_deref())
}

/// Reads the notes folder, registers the notes in root search and their commands, and
/// follows the folder.
pub fn start(
    app: &AppHandle,
    engine: &SearchEngine,
    output: Arc<Output>,
    settings: &spellbar_builtins::general::NotesSettings,
) -> Result<NotesRuntime, Box<dyn std::error::Error>> {
    let folder = folder_of(&settings.folder);
    std::fs::create_dir_all(&folder)?;
    let pins = UserFile::new(crate::paths::data_dir()?.join(PINS_FILE));
    let host = Arc::new(DesktopHost {
        app: app.clone(),
        output,
    });
    let notes = Notes::new(Library::new(folder, Some(pins)), host, settings.in_root);
    engine.register(Arc::new(notes::NotesProvider::new(&notes)));
    engine.register(Arc::new(notes::commands(&notes)));
    let runtime = NotesRuntime {
        notes,
        watch: Mutex::new(None),
    };
    runtime.watch(app);
    Ok(runtime)
}

impl NotesRuntime {
    /// Follows changed settings: another folder, or notes in root search or not.
    pub fn apply(&self, app: &AppHandle, settings: &spellbar_builtins::general::NotesSettings) {
        self.notes.set_in_root(settings.in_root);
        let folder = folder_of(&settings.folder);
        if folder != self.notes.library().folder() {
            if let Err(error) = std::fs::create_dir_all(&folder) {
                log::warn!(
                    "could not make the notes folder {}: {error}",
                    folder.display()
                );
            }
            self.notes.set_folder(folder);
            self.watch(app);
        }
        crate::bar::results_changed(app);
    }

    /// Watches the notes folder, replacing the watch of the folder before.
    fn watch(&self, app: &AppHandle) {
        let folder = self.notes.library().folder();
        let notes = Arc::downgrade(&self.notes);
        let handle = app.clone();
        let watch = spellbar_config::watch_folder(&folder, true, move || {
            if let Some(notes) = notes.upgrade() {
                notes.rescan();
                crate::bar::results_changed(&handle);
            }
        })
        .inspect_err(|error| {
            log::warn!(
                "not following the notes folder {}: {error}",
                folder.display()
            );
        })
        .ok();
        *self.watch.lock().unwrap_or_else(PoisonError::into_inner) = watch;
    }
}

/// Carries out what notes ask of the app.
struct DesktopHost {
    app: AppHandle,
    output: Arc<Output>,
}

impl NotesHost for DesktopHost {
    fn open(&self, id: Option<&str>, new_window: bool) {
        let app = self.app.clone();
        let id = id.map(str::to_owned);
        // Windows are made on the main thread; the bar's actions run on others.
        let _ = self
            .app
            .run_on_main_thread(move || open(&app, id, new_window));
    }

    fn copy_html(&self, html: &str, plain: &str) -> Result<(), String> {
        self.output.copy(&Contents {
            text: Some(plain.to_owned()),
            html: Some(html.to_owned()),
            ..Contents::default()
        })
    }

    fn trash(&self, path: &Path) -> Result<(), String> {
        spellbar_platform::system::move_to_trash(path).map_err(|error| error.to_string())
    }

    fn reveal(&self, path: &Path) -> Result<(), String> {
        spellbar_platform::shell::reveal(path).map_err(|error| error.to_string())
    }

    fn changed(&self, changes: &Changes) {
        // A renamed note keeps its windows.
        if let [renamed] = changes.changed.as_slice() {
            with_windows(|windows| {
                for showing in windows.showing.values_mut() {
                    if changes.removed.contains(showing) {
                        renamed.clone_into(showing);
                    }
                }
            });
        }
        let event = NotesChanged {
            changed: changes.changed.clone(),
            removed: changes.removed.clone(),
        };
        if let Err(error) = event.emit(&self.app) {
            log::debug!("could not tell the note windows: {error}");
        }
    }

    fn pinned(&self, id: &str, pinned: bool) {
        let labels: Vec<String> = with_windows(|windows| {
            windows
                .showing
                .iter()
                .filter(|(_, showing)| *showing == id)
                .map(|(label, _)| label.clone())
                .collect()
        });
        for label in labels {
            if let Some(window) = self.app.get_webview_window(&label) {
                let _ = window.set_always_on_top(pinned);
            }
        }
    }
}

fn is_note_window(label: &str) -> bool {
    label == LABEL
        || label
            .strip_prefix("notes-")
            .is_some_and(|number| number.parse::<u32>().is_ok())
}

/// Opens note `id` (or the note shown last, when `None`): in the window showing it, else the
/// first note window, else a new one; always a new one when `new_window`.
pub fn open(app: &AppHandle, id: Option<String>, new_window: bool) {
    crate::bar::hide(app);
    if !new_window {
        let label = with_windows(|windows| {
            id.as_ref()
                .and_then(|id| {
                    windows
                        .showing
                        .iter()
                        .find(|(label, showing)| {
                            *showing == id && app.get_webview_window(label).is_some()
                        })
                        .map(|(label, _)| label.clone())
                })
                .or_else(|| app.get_webview_window(LABEL).map(|_| LABEL.to_owned()))
        });
        if let Some(label) = label
            && let Some(window) = app.get_webview_window(&label)
        {
            if id.is_some() {
                with_windows(|windows| windows.targets.insert(label.clone(), id.clone()));
                if let Err(error) = ShowNote.emit_to(app, &label) {
                    log::debug!("could not show the note: {error}");
                }
            }
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
            return;
        }
    }
    let mut number = 1u32;
    let label = loop {
        let label = if number == 1 {
            LABEL.to_owned()
        } else {
            format!("notes-{number}")
        };
        if app.get_webview_window(&label).is_none() {
            break label;
        }
        number += 1;
    };
    let target = id.or_else(|| with_windows(|windows| windows.last.clone()));
    with_windows(|windows| windows.targets.insert(label.clone(), target));
    if let Err(error) = create(app, &label) {
        log::error!("could not open a note window: {error}");
        crate::hud::show_failure(app, "Could Not Open the Note");
    }
}

fn create(app: &AppHandle, label: &str) -> tauri::Result<()> {
    let mut builder = WebviewWindowBuilder::new(app, label, WebviewUrl::App("notes.html".into()))
        .title("Notes")
        .inner_size(WIDTH, HEIGHT)
        .min_inner_size(MIN_WIDTH, MIN_HEIGHT)
        .resizable(true)
        .decorations(true)
        .focused(true)
        .initialization_script(crate::bar::initialization_script(app, "notes"));
    // Each new window a step below and to the right of the last one.
    let open = app
        .webview_windows()
        .keys()
        .filter(|other| is_note_window(other))
        .count();
    match crate::bar::monitor_with_cursor(app) {
        Some(monitor) => {
            let scale = monitor.scale_factor();
            let size = monitor.size().to_logical::<f64>(scale);
            let origin = monitor.position().to_logical::<f64>(scale);
            #[allow(clippy::cast_precision_loss, reason = "a handful of windows")]
            let step = CASCADE * (open % 8) as f64;
            builder = builder.position(
                origin.x + size.width - WIDTH - 48.0 - step,
                origin.y + 72.0 + step,
            );
        }
        None => builder = builder.center(),
    }
    let dark = app.try_state::<AppState>().is_some_and(|state| {
        state.settings().appearance.theme == spellbar_builtins::general::Theme::Dark
    });
    if dark {
        builder = builder.background_color(tauri::webview::Color(30, 30, 34, 255));
    }
    let window = builder.build()?;
    let label = label.to_owned();
    let handle = app.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event {
            let shown = with_windows(|windows| {
                windows.targets.remove(&label);
                windows.showing.remove(&label)
            });
            left(&handle, shown);
        }
    });
    Ok(())
}

/// A window stopped showing note `id` (it closed or opened another note): an untitled note
/// left empty is deleted, unless another window still shows it.
fn left(app: &AppHandle, id: Option<String>) {
    let Some(id) = id else { return };
    if with_windows(|windows| windows.showing.values().any(|shown| *shown == id)) {
        return;
    }
    let Some(notes) = app
        .try_state::<AppState>()
        .and_then(|state| runtime(&state).ok())
    else {
        return;
    };
    tauri::async_runtime::spawn_blocking(move || {
        if notes.discard_if_empty(&id) {
            with_windows(|windows| {
                if windows.last.as_deref() == Some(id.as_str()) {
                    windows.last = None;
                }
            });
        }
    });
}

fn runtime(state: &AppState) -> Result<Arc<Notes>, CommandError> {
    state
        .notes
        .as_ref()
        .map(|runtime| Arc::clone(&runtime.notes))
        .ok_or_else(|| CommandError::Unsupported("Notes are not available".into()))
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, CommandError> + Send + 'static,
) -> Result<T, CommandError> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| CommandError::Failed(error.to_string()))?
}

/// The note the window should show, once: after it opened and after [`ShowNote`]. `None`
/// leaves the choice to the window (the most recent note).
#[tauri::command]
pub async fn notes_take_target(window: WebviewWindow) -> Result<Option<String>, CommandError> {
    Ok(with_windows(|windows| windows.targets.remove(window.label())).flatten())
}

/// Every note, pinned first, then the most recently changed.
#[tauri::command]
pub async fn notes_list(state: State<'_, AppState>) -> Result<Vec<NoteSummary>, CommandError> {
    Ok(runtime(&state)?.library().list())
}

/// Notes whose title or text holds every word of `query`.
#[tauri::command]
pub async fn notes_search(
    state: State<'_, AppState>,
    query: String,
) -> Result<Vec<NoteHit>, CommandError> {
    Ok(runtime(&state)?
        .library()
        .search(&query, 200)
        .into_iter()
        .map(|(note, line)| NoteHit { note, line })
        .collect())
}

/// Note `id` with its text, from disk.
#[tauri::command]
pub async fn notes_get(state: State<'_, AppState>, id: String) -> Result<NoteFile, CommandError> {
    let notes = runtime(&state)?;
    blocking(move || notes.library().get(&id).map_err(CommandError::NotFound)).await
}

/// Saves the window's text into note `id`; an untitled note may come back under a new ID.
#[tauri::command]
pub async fn notes_save(
    window: WebviewWindow,
    state: State<'_, AppState>,
    id: String,
    text: String,
) -> Result<NoteFile, CommandError> {
    let notes = runtime(&state)?;
    let label = window.label().to_owned();
    blocking(move || {
        let file = notes.save(&id, &text).map_err(CommandError::Failed)?;
        with_windows(|windows| {
            windows.showing.insert(label, file.summary.id.clone());
            windows.last = Some(file.summary.id.clone());
        });
        Ok(file)
    })
    .await
}

/// A new note titled `title`, or an untitled one.
#[tauri::command]
pub async fn notes_create(
    state: State<'_, AppState>,
    title: Option<String>,
) -> Result<NoteFile, CommandError> {
    let notes = runtime(&state)?;
    blocking(move || {
        notes
            .create(title.as_deref(), "")
            .map_err(CommandError::Failed)
    })
    .await
}

/// Today's daily note, created when missing.
#[tauri::command]
pub async fn notes_daily(state: State<'_, AppState>) -> Result<NoteFile, CommandError> {
    let notes = runtime(&state)?;
    blocking(move || notes.today().map_err(CommandError::Failed)).await
}

/// Moves note `id` to the trash.
#[tauri::command]
pub async fn notes_trash(state: State<'_, AppState>, id: String) -> Result<(), CommandError> {
    let notes = runtime(&state)?;
    blocking(move || notes.trash(&id).map_err(CommandError::Failed)).await
}

/// Pins note `id` (its windows float above others) or unpins it.
#[tauri::command]
pub async fn notes_set_pinned(
    state: State<'_, AppState>,
    id: String,
    pinned: bool,
) -> Result<(), CommandError> {
    runtime(&state)?.set_pinned(&id, pinned);
    Ok(())
}

/// The window shows note `id` now (`None`: none); it floats above others when the note is
/// pinned.
#[tauri::command]
pub async fn notes_showing(
    window: WebviewWindow,
    state: State<'_, AppState>,
    id: Option<String>,
) -> Result<(), CommandError> {
    let notes = runtime(&state)?;
    let pinned = id
        .as_deref()
        .is_some_and(|id| notes.library().is_pinned(id));
    let before = with_windows(|windows| match &id {
        Some(id) => {
            windows.last = Some(id.clone());
            windows
                .showing
                .insert(window.label().to_owned(), id.clone())
        }
        None => windows.showing.remove(window.label()),
    });
    let _ = window.set_always_on_top(pinned);
    if before != id {
        left(window.app_handle(), before);
    }
    Ok(())
}

/// Opens note `id` in a new window.
#[tauri::command]
pub async fn notes_open_window(app: AppHandle, id: String) -> Result<(), CommandError> {
    let handle = app.clone();
    app.run_on_main_thread(move || open(&handle, Some(id), true))
        .map_err(|error| CommandError::Failed(error.to_string()))
}

/// Copies `text` (the window's note) as Markdown, HTML or plain text.
#[tauri::command]
pub async fn notes_copy(
    state: State<'_, AppState>,
    text: String,
    format: NoteFormat,
) -> Result<(), CommandError> {
    let output = Arc::clone(&state.output);
    blocking(move || {
        let contents = match format {
            NoteFormat::Markdown => Contents::text(text),
            NoteFormat::Plain => Contents::text(notes::markdown::to_plain(&text)),
            NoteFormat::Html => Contents {
                text: Some(notes::markdown::to_plain(&text)),
                html: Some(notes::markdown::to_html(&text)),
                ..Contents::default()
            },
        };
        output.copy(&contents).map_err(CommandError::Failed)
    })
    .await
}

/// Saves `text` as a Markdown or HTML file where the user picks; the path, or `None` when
/// cancelled.
#[tauri::command]
pub async fn notes_export(
    app: AppHandle,
    window: WebviewWindow,
    title: String,
    text: String,
    format: NoteFormat,
) -> Result<Option<String>, CommandError> {
    let (extension, filter, contents) = match format {
        NoteFormat::Markdown | NoteFormat::Plain => ("md", "Markdown", text),
        NoteFormat::Html => (
            "html",
            "HTML",
            notes::markdown::to_html_document(&title, &text),
        ),
    };
    let mut dialog = app
        .dialog()
        .file()
        .set_title("Export Note")
        .set_parent(&window)
        .set_file_name(format!("{}.{extension}", notes::library::file_stem(&title)))
        .add_filter(filter, &[extension]);
    // The documents folder, else home: never the folder the app happened to start in.
    if let Ok(dir) = app.path().document_dir().or_else(|_| app.path().home_dir()) {
        dialog = dialog.set_directory(dir);
    }
    blocking(move || {
        let Some(path) = dialog
            .blocking_save_file()
            .and_then(|path| path.into_path().ok())
        else {
            return Ok(None);
        };
        std::fs::write(&path, contents)
            .map_err(|error| CommandError::Failed(format!("{}: {error}", path.display())))?;
        Ok(Some(path.display().to_string()))
    })
    .await
}

/// Shows note `id` (or the notes folder, when `None`) in the file manager.
#[tauri::command]
pub async fn notes_reveal(
    state: State<'_, AppState>,
    id: Option<String>,
) -> Result<(), CommandError> {
    let notes = runtime(&state)?;
    let path = match id {
        Some(id) => notes
            .library()
            .path_of(&id)
            .map_err(CommandError::InvalidArgument)?,
        None => notes.library().folder(),
    };
    blocking(move || {
        spellbar_platform::shell::reveal(&path)
            .map_err(|error| CommandError::Failed(error.to_string()))
    })
    .await
}

/// The notes folder, for the settings page.
#[tauri::command]
pub async fn notes_folder(state: State<'_, AppState>) -> Result<String, CommandError> {
    Ok(runtime(&state)?.library().folder().display().to_string())
}
