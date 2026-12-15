//! Notes (NOTE-1): Markdown notes in a folder of plain files, written in floating note windows
//! and found from the bar.
//!
//! The [`Library`] reads the notes folder (`[notes] folder`, the data folder's `notes` by
//! default) and keeps every note in memory for search; the app rescans it when the folder
//! watcher reports a change, so notes edited, added or removed with other programs show up
//! right away. Root search lists notes by title (and, from three characters, by the words
//! inside them) in their own section; the `notes` scope searches them alone. The commands:
//!
//! - **New Note** (an optional title) creates a note and opens it in a note window.
//! - **Open Daily Note** opens today's note in `Daily/`, created with a task list.
//! - **Search Notes** lists the notes with their text in the detail pane, searching titles
//!   and text, with every note action.
//! - **Open Notes** opens the notes window at the note shown last.
//!
//! The windows themselves belong to the app ([`NotesHost`]).

pub mod library;
pub mod markdown;
#[cfg(test)]
mod tests;
mod view;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use spellbar_core::protocol::{Accessory, ActionSpec as Action, ArgumentSpec, Icon};
use spellbar_core::providers::{Command, CommandsProvider};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Confirmation, Item, ItemId, ItemKind, Outcome,
    Provider, ScopeSpec, ScopeTarget, SectionKind, ViewNotifier,
};

pub use library::{Changes, Library, NoteFile, NoteSummary};
pub use view::SearchNotesView;

/// Provider ID of the notes in root search.
pub const PROVIDER: &str = "notes";
/// Provider ID of the note commands.
pub const COMMANDS_PROVIDER: &str = "note-commands";
/// Shortest query whose words are looked up inside notes in root search.
const CONTENT_QUERY_CHARS: usize = 3;
/// Most notes found by their text in root search.
const CONTENT_RESULTS: usize = 8;
/// Open lists refreshed when notes change; older ones are forgotten.
const MAX_NOTIFIERS: usize = 8;

/// Actions on a note, in root search and Search Notes.
pub(crate) mod actions {
    pub const OPEN: &str = "open";
    pub const OPEN_NEW_WINDOW: &str = "open-new-window";
    pub const COPY_MARKDOWN: &str = "copy-markdown";
    pub const COPY_HTML: &str = "copy-html";
    pub const COPY_PLAIN: &str = "copy-plain";
    pub const PIN: &str = "pin";
    pub const REVEAL: &str = "reveal";
    pub const TRASH: &str = "trash";
}

/// What notes need from the app.
pub trait NotesHost: Send + Sync {
    /// Opens note `id` in a note window: the window that shows it already, else the notes
    /// window, else a new one; in a new window when `new_window`. `None` opens the notes
    /// window at the note it showed last.
    fn open(&self, id: Option<&str>, new_window: bool);
    /// Puts `html` with `plain` beside it on the clipboard.
    ///
    /// # Errors
    ///
    /// When the clipboard cannot be written.
    fn copy_html(&self, html: &str, plain: &str) -> Result<(), String>;
    /// Moves `path` to the trash.
    ///
    /// # Errors
    ///
    /// When it cannot.
    fn trash(&self, path: &Path) -> Result<(), String>;
    /// Shows `path` in the file manager.
    ///
    /// # Errors
    ///
    /// When it cannot.
    fn reveal(&self, path: &Path) -> Result<(), String>;
    /// Notes changed, by the app or on disk: open note windows hear of it.
    fn changed(&self, changes: &Changes);
    /// A note was pinned or unpinned: its windows float above others, or stop.
    fn pinned(&self, id: &str, pinned: bool);
}

/// The notes: the folder, root search's items and the open lists.
pub struct Notes {
    library: Library,
    host: Arc<dyn NotesHost>,
    in_root: AtomicBool,
    items: Mutex<Arc<[Item]>>,
    notifiers: Mutex<Vec<ViewNotifier>>,
}

impl std::fmt::Debug for Notes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Notes")
            .field("folder", &self.library.folder())
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn glyph(name: &str) -> Icon {
    Icon::Glyph { name: name.into() }
}

impl Notes {
    /// The notes of `library`, read once now; listed in root search when `in_root`.
    pub fn new(library: Library, host: Arc<dyn NotesHost>, in_root: bool) -> Arc<Self> {
        let notes = Arc::new(Self {
            library,
            host,
            in_root: AtomicBool::new(in_root),
            items: Mutex::new(Arc::from(Vec::new())),
            notifiers: Mutex::new(Vec::new()),
        });
        notes.library.rescan();
        notes.rebuild_items();
        notes
    }

    /// The notes folder.
    pub fn library(&self) -> &Library {
        &self.library
    }

    /// The host.
    pub fn host(&self) -> &Arc<dyn NotesHost> {
        &self.host
    }

    /// Reads the folder again, after the watcher saw a change; tells windows and lists.
    pub fn rescan(&self) {
        let changes = self.library.rescan();
        if !changes.is_empty() {
            self.after_change(&changes);
        }
    }

    /// Moves to another notes folder.
    pub fn set_folder(&self, folder: std::path::PathBuf) {
        let changes = self.library.set_folder(folder);
        self.after_change(&changes);
    }

    /// Lists notes in root search, or stops.
    pub fn set_in_root(&self, in_root: bool) {
        if self.in_root.swap(in_root, Ordering::Relaxed) != in_root {
            self.rebuild_items();
        }
    }

    /// Whether notes are listed in root search.
    pub fn in_root(&self) -> bool {
        self.in_root.load(Ordering::Relaxed)
    }

    /// Saves `text` into note `id` (renaming an untitled note after its title) and tells
    /// everyone but the window that saved.
    ///
    /// # Errors
    ///
    /// When it cannot be written.
    pub fn save(&self, id: &str, text: &str) -> Result<NoteFile, String> {
        let file = self.library.save(id, text)?;
        let mut changes = Changes {
            changed: vec![file.summary.id.clone()],
            removed: Vec::new(),
        };
        if file.summary.id != id {
            changes.removed.push(id.to_owned());
        }
        self.after_change(&changes);
        Ok(file)
    }

    /// Creates a note titled `title`, or an untitled one.
    ///
    /// # Errors
    ///
    /// When it cannot be written.
    pub fn create(&self, title: Option<&str>, body: &str) -> Result<NoteFile, String> {
        let file = self.library.create(title, body)?;
        self.after_change(&Changes {
            changed: vec![file.summary.id.clone()],
            removed: Vec::new(),
        });
        Ok(file)
    }

    /// Today's daily note, created when missing.
    ///
    /// # Errors
    ///
    /// When it cannot be read or created.
    pub fn today(&self) -> Result<NoteFile, String> {
        let now = crate::format::local(crate::format::now_ms())
            .ok_or_else(|| "Could not read today's date".to_owned())?;
        let date = now.strftime("%Y-%m-%d").to_string();
        let heading = now.strftime("%A, %B %-d, %Y").to_string();
        let existed = self
            .library
            .path_of(&format!("{}/{date}.md", library::DAILY_FOLDER))
            .is_ok_and(|path| path.exists());
        let file = self.library.daily(&date, &heading)?;
        if !existed {
            self.after_change(&Changes {
                changed: vec![file.summary.id.clone()],
                removed: Vec::new(),
            });
        }
        Ok(file)
    }

    /// Moves note `id` to the trash.
    ///
    /// # Errors
    ///
    /// When there is no such note or it cannot be moved.
    pub fn trash(&self, id: &str) -> Result<(), String> {
        self.library.delete(id, |path| self.host.trash(path))?;
        self.after_change(&Changes {
            changed: Vec::new(),
            removed: vec![id.to_owned()],
        });
        Ok(())
    }

    /// Deletes note `id` when it is still untitled and holds nothing but blank lines, as a
    /// note window leaves it (it closes or opens another note): a new note nobody wrote in
    /// leaves nothing behind. Pinned notes stay. Returns whether the note was deleted.
    pub fn discard_if_empty(&self, id: &str) -> bool {
        if !library::is_untitled(id) || self.library.is_pinned(id) {
            return false;
        }
        match self.library.get(id) {
            Ok(file) if file.text.trim().is_empty() => {}
            _ => return false,
        }
        let removed = self.library.delete(id, |path| {
            std::fs::remove_file(path)
                .map_err(|error| format!("Could not delete the note: {error}"))
        });
        if let Err(error) = removed {
            log::warn!("could not delete the empty note {id}: {error}");
            return false;
        }
        self.after_change(&Changes {
            changed: Vec::new(),
            removed: vec![id.to_owned()],
        });
        true
    }

    /// Pins note `id` or unpins it.
    pub fn set_pinned(&self, id: &str, pinned: bool) {
        self.library.set_pinned(id, pinned);
        self.host.pinned(id, pinned);
        self.after_change(&Changes {
            changed: vec![id.to_owned()],
            removed: Vec::new(),
        });
    }

    /// Copies note `id` as Markdown, HTML (with the plain text beside it) or plain text.
    ///
    /// # Errors
    ///
    /// When there is no such note or the clipboard cannot be written.
    pub fn copy_html(&self, id: &str) -> Result<(), String> {
        let text = self.note_text(id)?;
        self.host
            .copy_html(&markdown::to_html(&text), &markdown::to_plain(&text))
    }

    fn note_text(&self, id: &str) -> Result<String, String> {
        match self.library.text(id) {
            Some(text) => Ok(text),
            None => self.library.get(id).map(|file| file.text),
        }
    }

    /// Lets an open list be refreshed when notes change.
    pub fn attach(&self, notifier: ViewNotifier) {
        let mut notifiers = lock(&self.notifiers);
        notifiers.push(notifier);
        let excess = notifiers.len().saturating_sub(MAX_NOTIFIERS);
        notifiers.drain(..excess);
    }

    fn after_change(&self, changes: &Changes) {
        self.rebuild_items();
        for notifier in lock(&self.notifiers).iter() {
            notifier.notify();
        }
        self.host.changed(changes);
    }

    fn rebuild_items(&self) {
        let items: Arc<[Item]> = if self.in_root() {
            self.library
                .list()
                .iter()
                .map(|note| item(note, None))
                .collect()
        } else {
            Arc::from(Vec::new())
        };
        *lock(&self.items) = items;
    }

    fn items(&self) -> Arc<[Item]> {
        Arc::clone(&lock(&self.items))
    }

    /// Runs `action` on note `id`.
    pub(crate) fn perform(
        &self,
        id: &str,
        action: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let failed = |error: String| ActionError::Failed(error);
        match action {
            actions::OPEN => {
                self.host.open(Some(id), false);
                Ok(ActionOutcome::Close.into())
            }
            actions::OPEN_NEW_WINDOW => {
                self.host.open(Some(id), true);
                Ok(ActionOutcome::Close.into())
            }
            actions::COPY_MARKDOWN => Ok(ActionOutcome::CopyText {
                text: self.note_text(id).map_err(failed)?,
            }
            .into()),
            actions::COPY_PLAIN => Ok(ActionOutcome::CopyText {
                text: markdown::to_plain(&self.note_text(id).map_err(failed)?),
            }
            .into()),
            actions::COPY_HTML => {
                self.copy_html(id).map_err(failed)?;
                Ok(ActionOutcome::Hud {
                    message: "Copied as HTML".into(),
                }
                .into())
            }
            actions::PIN => {
                let pinned = !self.library.is_pinned(id);
                self.set_pinned(id, pinned);
                Ok(Outcome::Refresh)
            }
            actions::REVEAL => {
                let path = self.library.path_of(id).map_err(failed)?;
                self.host.reveal(&path).map_err(failed)?;
                Ok(ActionOutcome::Close.into())
            }
            actions::TRASH => {
                if !context.confirmed {
                    let title = self
                        .library
                        .summary(id)
                        .map_or_else(|| id.to_owned(), |note| note.title);
                    return Ok(ActionOutcome::Confirm {
                        confirmation: Confirmation {
                            title: format!("Move “{title}” to the Trash?"),
                            message: Some("You can put it back from the Trash.".into()),
                            confirm_title: "Move to Trash".into(),
                            destructive: true,
                        },
                    }
                    .into());
                }
                self.trash(id).map_err(failed)?;
                Ok(ActionOutcome::Toast {
                    style: spellbar_core::ToastStyle::Success,
                    message: "Moved to Trash".into(),
                }
                .into())
            }
            other => Err(ActionError::Unsupported {
                item: id.into(),
                action: other.into(),
            }),
        }
    }
}

/// The actions of a note, Open first.
pub(crate) fn note_actions(pinned: bool) -> Vec<Action> {
    vec![
        Action::new(actions::OPEN, "Open Note").with_shortcut("Enter"),
        Action::new(actions::OPEN_NEW_WINDOW, "Open in New Window").with_shortcut("mod+Enter"),
        Action::new(actions::COPY_MARKDOWN, "Copy as Markdown").with_shortcut("mod+shift+c"),
        Action::new(actions::COPY_HTML, "Copy as HTML"),
        Action::new(actions::COPY_PLAIN, "Copy as Plain Text"),
        Action::new(actions::PIN, if pinned { "Unpin Note" } else { "Pin Note" })
            .with_shortcut("mod+shift+p"),
        Action::new(actions::REVEAL, "Show in Folder").with_shortcut("mod+shift+f"),
        Action::new(actions::TRASH, "Move to Trash")
            .with_shortcut("ctrl+x")
            .destructive(),
    ]
}

/// The root search item of `note`, with the line that matched when found by its text.
fn item(note: &NoteSummary, line: Option<String>) -> Item {
    let mut item = Item::new(ItemId::new(PROVIDER, &note.id), note.title.clone())
        .with_kind(ItemKind::Note)
        .with_icon(glyph(if note.daily {
            "calendar-days"
        } else {
            "sticky-note"
        }));
    let subtitle = line.unwrap_or_else(|| note.excerpt.clone());
    if !subtitle.is_empty() {
        item = item.with_subtitle(subtitle);
    }
    for action in note_actions(note.pinned) {
        item = item.with_action(action);
    }
    if note.tasks_total > 0 {
        item.accessories.push(Accessory::Text {
            text: format!("{}/{}", note.tasks_done, note.tasks_total),
        });
    }
    if note.pinned {
        item.accessories.push(Accessory::Tag {
            text: "Pinned".into(),
        });
    }
    item.payload = Some(note.id.as_str().into());
    item
}

/// Root search's view of the notes.
#[derive(Debug)]
pub struct NotesProvider(Arc<Notes>);

impl NotesProvider {
    /// Notes in root search.
    pub fn new(notes: &Arc<Notes>) -> Self {
        Self(Arc::clone(notes))
    }
}

impl Provider for NotesProvider {
    fn id(&self) -> &str {
        PROVIDER
    }

    fn section(&self) -> SectionKind {
        SectionKind::Notes
    }

    fn items(&self) -> Arc<[Item]> {
        self.0.items()
    }

    fn min_query_chars(&self) -> usize {
        2
    }

    fn scopes(&self) -> Vec<ScopeSpec> {
        vec![
            ScopeSpec::new(
                "notes",
                "Notes",
                &["n"],
                ScopeTarget::Command(ItemId::new(COMMANDS_PROVIDER, "search")),
            )
            .with_icon(glyph("sticky-note"))
            .with_placeholder("Search notes…"),
        ]
    }

    fn query_items(&self, query: &str) -> Vec<Item> {
        if !self.0.in_root() || query.chars().count() < CONTENT_QUERY_CHARS {
            return Vec::new();
        }
        self.0
            .library
            .search(query, CONTENT_RESULTS)
            .into_iter()
            .filter_map(|(note, line)| {
                // Notes found by their title are already among the items.
                let line = line?;
                let mut found = item(&note, Some(line.clone()));
                // The engine matches the words it finds inside the note too.
                found.keywords.push(line);
                Some(found)
            })
            .collect()
    }

    fn perform(
        &self,
        item: &Item,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let id = item.payload.as_deref().unwrap_or_else(|| item.id.key());
        self.0.perform(id, action_id, context)
    }
}

/// The note commands: New Note, Open Daily Note, Search Notes, Open Notes.
pub fn commands(notes: &Arc<Notes>) -> CommandsProvider {
    let new = {
        let notes = Arc::clone(notes);
        Command::new(
            "new",
            "New Note",
            move |_: &str, context: &ActionContext| {
                let title = context.arguments.first().map(String::as_str);
                let file = notes.create(title, "").map_err(ActionError::Failed)?;
                notes.host.open(Some(&file.summary.id), false);
                Ok(ActionOutcome::Close.into())
            },
        )
        .with_subtitle("A Markdown note in a floating window")
        .with_icon(glyph("square-pen"))
        .with_keywords(&["note", "write", "jot", "scratchpad", "markdown", "memo"])
        .with_argument(ArgumentSpec::text("title", "Title").optional())
        .with_action(Action::new("open", "Create Note").with_shortcut("Enter"))
    };
    let daily = {
        let notes = Arc::clone(notes);
        Command::new(
            "daily",
            "Open Daily Note",
            move |_: &str, _: &ActionContext| {
                let file = notes.today().map_err(ActionError::Failed)?;
                notes.host.open(Some(&file.summary.id), false);
                Ok(ActionOutcome::Close.into())
            },
        )
        .with_subtitle("Today's note, with a task list")
        .with_icon(glyph("calendar-days"))
        .with_keywords(&["today", "journal", "diary", "daily", "notes", "todo"])
        .with_action(Action::new("open", "Open Daily Note").with_shortcut("Enter"))
    };
    let search = {
        let notes = Arc::clone(notes);
        Command::new(
            "search",
            "Search Notes",
            move |_: &str, _: &ActionContext| {
                Ok(Outcome::Push(Box::new(SearchNotesView::new(Arc::clone(
                    &notes,
                )))))
            },
        )
        .with_subtitle("Titles and text of your notes")
        .with_icon(glyph("sticky-note"))
        .with_keywords(&["notes", "find", "markdown", "memo"])
        .with_action(Action::new("open", "Open Command").with_shortcut("Enter"))
    };
    let open = {
        let notes = Arc::clone(notes);
        Command::new("open", "Open Notes", move |_: &str, _: &ActionContext| {
            notes.host.open(None, false);
            Ok(ActionOutcome::Close.into())
        })
        .with_subtitle("The notes window")
        .with_icon(glyph("notebook-pen"))
        .with_keywords(&["notes", "notebook", "markdown", "scratchpad", "window"])
        .with_action(Action::new("open", "Open Notes").with_shortcut("Enter"))
    };
    CommandsProvider::new(
        COMMANDS_PROVIDER,
        SectionKind::Commands,
        vec![new, daily, search, open],
    )
}
