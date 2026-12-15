//! The notes folder: plain Markdown files, read into memory for search and kept in step with
//! the disk.
//!
//! A note's ID is its path inside the folder with `/` between folders (`Ideas.md`,
//! `Daily/2026-12-13.md`). Every `.md` and `.markdown` file under the folder is a note, except
//! in hidden folders; files the user adds, edits, moves or deletes with other programs show up
//! after [`Library::rescan`], which the app runs when the folder watcher reports a change.
//! Writes are atomic ([`UserFile::write`]), and a write remembers the file's new size and
//! time, so the app's own saves are not reported back as outside changes.

use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use spellbar_config::UserFile;

use super::markdown;

/// The folder daily notes go into.
pub const DAILY_FOLDER: &str = "Daily";
/// Most notes read; the rest are left out of lists and search.
const MAX_NOTES: usize = 5_000;
/// Largest note read, in bytes.
const MAX_NOTE_BYTES: u64 = 2 * 1024 * 1024;
/// Deepest folder level read below the notes folder.
const MAX_DEPTH: usize = 6;
/// What a note without a title is called, and its file until it has one.
pub const UNTITLED: &str = "Untitled";

/// A note as lists show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct NoteSummary {
    /// Its path inside the notes folder, with `/` between folders.
    pub id: String,
    /// Its first line of text, else its file name.
    pub title: String,
    /// The text after the title, on one line.
    pub excerpt: String,
    /// When the file last changed, in milliseconds since the Unix epoch.
    #[cfg_attr(feature = "specta", specta(type = f64))]
    pub modified_ms: i64,
    /// Ticked tasks.
    pub tasks_done: u32,
    /// All tasks.
    pub tasks_total: u32,
    /// A daily note.
    pub daily: bool,
    /// Pinned: first in lists, and its windows float above other windows.
    pub pinned: bool,
}

/// A note with its text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct NoteFile {
    /// What lists show.
    pub summary: NoteSummary,
    /// The Markdown.
    pub text: String,
}

/// Notes that changed on disk since the last look.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    /// Notes that are new or whose text changed.
    pub changed: Vec<String>,
    /// Notes that are gone.
    pub removed: Vec<String>,
}

impl Changes {
    /// Nothing changed.
    pub fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.removed.is_empty()
    }
}

/// A note read into memory.
#[derive(Debug, Clone)]
struct Cached {
    text: String,
    /// Lower case, for search.
    lower: String,
    size: u64,
    modified: SystemTime,
    summary: NoteSummary,
}

/// The pinned notes, kept in the data folder.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    pinned: Vec<String>,
}

#[derive(Debug)]
struct State {
    folder: PathBuf,
    notes: HashMap<String, Cached>,
    pinned: Vec<String>,
}

/// The notes folder.
#[derive(Debug)]
pub struct Library {
    state: Mutex<State>,
    /// Where pinned notes are remembered; `None` in tests.
    saved: Option<UserFile>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn millis(time: SystemTime) -> i64 {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

/// Whether `id` names a daily note.
pub fn is_daily(id: &str) -> bool {
    id.strip_prefix(DAILY_FOLDER)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// The file name a note with `title` gets: the title without characters file systems refuse,
/// at most 80 characters.
pub fn file_stem(title: &str) -> String {
    let mut stem: String = title
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    stem = stem.split_whitespace().collect::<Vec<_>>().join(" ");
    let stem = stem.trim_matches(|c: char| c == '.' || c == ' ' || c == '-');
    let mut stem: String = stem.chars().take(80).collect();
    stem.truncate(stem.trim_end().len());
    if stem.is_empty() {
        UNTITLED.to_owned()
    } else {
        stem
    }
}

/// Whether a note's file is still named like an untitled note (`Untitled.md`,
/// `Untitled 3.md`), so it takes its title's name once it has one.
pub fn is_untitled(id: &str) -> bool {
    let name = id.rsplit('/').next().unwrap_or(id);
    let stem = name.strip_suffix(".md").unwrap_or(name);
    stem == UNTITLED
        || stem
            .strip_prefix(UNTITLED)
            .and_then(|rest| rest.strip_prefix(' '))
            .is_some_and(|number| number.parse::<u32>().is_ok())
}

fn is_note_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("md") || extension.eq_ignore_ascii_case("markdown")
        })
}

impl Library {
    /// The notes in `folder`, with pinned notes remembered in `saved`. Reads nothing until
    /// [`rescan`](Self::rescan).
    pub fn new(folder: PathBuf, saved: Option<UserFile>) -> Self {
        let pinned = saved
            .as_ref()
            .and_then(|file| {
                file.read()
                    .inspect_err(|error| log::warn!("could not read the pinned notes: {error}"))
                    .ok()
                    .flatten()
            })
            .and_then(|text| serde_json::from_str::<Saved>(&text).ok())
            .map(|saved| saved.pinned)
            .unwrap_or_default();
        Self {
            state: Mutex::new(State {
                folder,
                notes: HashMap::new(),
                pinned,
            }),
            saved,
        }
    }

    /// The notes folder.
    pub fn folder(&self) -> PathBuf {
        lock(&self.state).folder.clone()
    }

    /// Moves to another notes folder and reads it; every note counts as changed.
    pub fn set_folder(&self, folder: PathBuf) -> Changes {
        let removed = {
            let mut state = lock(&self.state);
            if state.folder == folder {
                return Changes::default();
            }
            state.folder = folder;
            state.notes.drain().map(|(id, _)| id).collect()
        };
        let mut changes = self.rescan();
        changes.removed = removed;
        changes.removed.retain(|id| !changes.changed.contains(id));
        changes
    }

    /// The file of note `id`, refusing IDs that leave the folder or are not Markdown.
    ///
    /// # Errors
    ///
    /// When `id` is not a note's ID.
    pub fn path_of(&self, id: &str) -> Result<PathBuf, String> {
        let relative = Path::new(id);
        let fine = !id.is_empty()
            && is_note_file(relative)
            && relative.components().all(|component| match component {
                Component::Normal(part) => !part.to_string_lossy().starts_with('.'),
                _ => false,
            });
        if !fine {
            return Err(format!("“{id}” is not a note"));
        }
        Ok(self.folder().join(relative))
    }

    /// Reads the folder again and tells which notes changed, appeared or went away.
    pub fn rescan(&self) -> Changes {
        let folder = self.folder();
        let mut found: Vec<(String, PathBuf, fs::Metadata)> = Vec::new();
        walk(&folder, &folder, 0, &mut found);
        found.sort_by(|a, b| a.0.cmp(&b.0));
        found.truncate(MAX_NOTES);

        let mut changes = Changes::default();
        let mut state = lock(&self.state);
        if state.folder != folder {
            return changes;
        }
        let mut seen = std::collections::HashSet::new();
        for (id, path, metadata) in found {
            seen.insert(id.clone());
            let modified = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let size = metadata.len();
            if state
                .notes
                .get(&id)
                .is_some_and(|cached| cached.modified == modified && cached.size == size)
            {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            if state
                .notes
                .get(&id)
                .is_some_and(|cached| cached.text == text)
            {
                if let Some(cached) = state.notes.get_mut(&id) {
                    cached.modified = modified;
                    cached.size = size;
                }
                continue;
            }
            let pinned = state.pinned.contains(&id);
            state
                .notes
                .insert(id.clone(), cached(&id, text, size, modified, pinned));
            changes.changed.push(id);
        }
        let gone: Vec<String> = state
            .notes
            .keys()
            .filter(|id| !seen.contains(*id))
            .cloned()
            .collect();
        for id in gone {
            state.notes.remove(&id);
            changes.removed.push(id);
        }
        changes.removed.sort();
        changes
    }

    /// Every note: pinned first, then the most recently changed.
    pub fn list(&self) -> Vec<NoteSummary> {
        let mut notes: Vec<NoteSummary> = lock(&self.state)
            .notes
            .values()
            .map(|cached| cached.summary.clone())
            .collect();
        notes.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then(b.modified_ms.cmp(&a.modified_ms))
                .then_with(|| a.title.cmp(&b.title))
        });
        notes
    }

    /// Note `id` as read last.
    pub fn summary(&self, id: &str) -> Option<NoteSummary> {
        lock(&self.state)
            .notes
            .get(id)
            .map(|cached| cached.summary.clone())
    }

    /// Note `id` with its text, read from disk.
    ///
    /// # Errors
    ///
    /// When there is no such note or it cannot be read.
    pub fn get(&self, id: &str) -> Result<NoteFile, String> {
        let path = self.path_of(id)?;
        let text = fs::read_to_string(&path).map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => format!("The note “{id}” no longer exists"),
            _ => format!("Could not read the note: {error}"),
        })?;
        Ok(self.remember(id, &path, text))
    }

    /// Note `id`'s text as read last, for search and copying.
    pub fn text(&self, id: &str) -> Option<String> {
        lock(&self.state)
            .notes
            .get(id)
            .map(|cached| cached.text.clone())
    }

    /// Puts `text` into note `id`. A note still named like an untitled one is renamed after
    /// its title, so the returned note may have a new ID.
    ///
    /// # Errors
    ///
    /// When the note cannot be written.
    pub fn save(&self, id: &str, text: &str) -> Result<NoteFile, String> {
        let mut path = self.path_of(id)?;
        let mut id = id.to_owned();
        if is_untitled(&id)
            && let Some(title) = markdown::title(text)
        {
            let parent = id.rsplit_once('/').map(|(parent, _)| parent.to_owned());
            let (new_id, new_path) = self.free_name(parent.as_deref(), &file_stem(&title));
            if !is_untitled(&new_id) {
                if path.exists() {
                    fs::rename(&path, &new_path)
                        .map_err(|error| format!("Could not rename the note: {error}"))?;
                }
                self.forget(&id);
                self.move_pin(&id, &new_id);
                id = new_id;
                path = new_path;
            }
        }
        UserFile::new(&path)
            .write(text)
            .map_err(|error| format!("Could not save the note: {error}"))?;
        Ok(self.remember(&id, &path, text.to_owned()))
    }

    /// A new note at the top of the folder, titled `title` (as its first heading) or
    /// untitled, with `body` under the title.
    ///
    /// # Errors
    ///
    /// When the note cannot be written.
    pub fn create(&self, title: Option<&str>, body: &str) -> Result<NoteFile, String> {
        let title = title.map(str::trim).filter(|title| !title.is_empty());
        let stem = title.map_or_else(|| UNTITLED.to_owned(), file_stem);
        let (id, path) = self.free_name(None, &stem);
        let text = match title {
            Some(title) if body.is_empty() => format!("# {title}\n\n"),
            Some(title) => format!("# {title}\n\n{body}"),
            None => body.to_owned(),
        };
        UserFile::new(&path)
            .write(&text)
            .map_err(|error| format!("Could not create the note: {error}"))?;
        Ok(self.remember(&id, &path, text))
    }

    /// The daily note of `date` (`YYYY-MM-DD`), titled `heading`, created when missing.
    ///
    /// # Errors
    ///
    /// When it cannot be read or created.
    pub fn daily(&self, date: &str, heading: &str) -> Result<NoteFile, String> {
        let id = format!("{DAILY_FOLDER}/{date}.md");
        let path = self.path_of(&id)?;
        if path.exists() {
            return self.get(&id);
        }
        let text = format!("# {heading}\n\n- [ ] ");
        UserFile::new(&path)
            .write(&text)
            .map_err(|error| format!("Could not create the daily note: {error}"))?;
        Ok(self.remember(&id, &path, text))
    }

    /// Removes note `id` with `remove`, which moves the file to the trash.
    ///
    /// # Errors
    ///
    /// When there is no such note or `remove` fails.
    pub fn delete(
        &self,
        id: &str,
        remove: impl FnOnce(&Path) -> Result<(), String>,
    ) -> Result<(), String> {
        let path = self.path_of(id)?;
        remove(&path)?;
        self.forget(id);
        let pinned = {
            let mut state = lock(&self.state);
            let before = state.pinned.len();
            state.pinned.retain(|pinned| pinned != id);
            state.pinned.len() != before
        };
        if pinned {
            self.save_pins();
        }
        Ok(())
    }

    /// Pins note `id` or unpins it.
    pub fn set_pinned(&self, id: &str, pinned: bool) {
        {
            let mut state = lock(&self.state);
            state.pinned.retain(|other| other != id);
            if pinned {
                state.pinned.push(id.to_owned());
            }
            if let Some(cached) = state.notes.get_mut(id) {
                cached.summary.pinned = pinned;
            }
        }
        self.save_pins();
    }

    /// Whether note `id` is pinned.
    pub fn is_pinned(&self, id: &str) -> bool {
        lock(&self.state).pinned.iter().any(|other| other == id)
    }

    /// Notes whose title or text holds every word of `query`, best first: title matches
    /// before text matches, then the most recently changed. Each comes with the line that
    /// matched, when it is not the title.
    pub fn search(&self, query: &str, limit: usize) -> Vec<(NoteSummary, Option<String>)> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return self
                .list()
                .into_iter()
                .take(limit)
                .map(|note| (note, None))
                .collect();
        }
        let state = lock(&self.state);
        let mut found: Vec<(u8, &Cached)> = state
            .notes
            .values()
            .filter_map(|cached| {
                let title = cached.summary.title.to_lowercase();
                let in_title = words.iter().all(|word| title.contains(word.as_str()));
                if in_title {
                    return Some((0, cached));
                }
                let everywhere = words.iter().all(|word| {
                    title.contains(word.as_str()) || cached.lower.contains(word.as_str())
                });
                everywhere.then_some((1, cached))
            })
            .collect();
        found.sort_by(|(a_rank, a), (b_rank, b)| {
            a_rank
                .cmp(b_rank)
                .then(b.summary.pinned.cmp(&a.summary.pinned))
                .then(b.summary.modified_ms.cmp(&a.summary.modified_ms))
        });
        found
            .into_iter()
            .take(limit)
            .map(|(rank, cached)| {
                let line = (rank > 0)
                    .then(|| matching_line(&cached.text, &words))
                    .flatten();
                (cached.summary.clone(), line)
            })
            .collect()
    }

    /// An ID and path for a new note named `stem` in `parent` that no file has yet:
    /// `Ideas.md`, else `Ideas 2.md`, `Ideas 3.md`…
    fn free_name(&self, parent: Option<&str>, stem: &str) -> (String, PathBuf) {
        let folder = self.folder();
        let prefix = parent
            .map(|parent| format!("{parent}/"))
            .unwrap_or_default();
        for number in 1u32.. {
            let name = if number == 1 {
                format!("{stem}.md")
            } else {
                format!("{stem} {number}.md")
            };
            let id = format!("{prefix}{name}");
            let path = folder.join(&id);
            let taken = path.exists() || lock(&self.state).notes.contains_key(&id);
            if !taken {
                return (id, path);
            }
        }
        unreachable!("some number is free")
    }

    fn remember(&self, id: &str, path: &Path, text: String) -> NoteFile {
        let metadata = fs::metadata(path).ok();
        let size = metadata
            .as_ref()
            .map_or(text.len() as u64, fs::Metadata::len);
        let modified = metadata
            .and_then(|metadata| metadata.modified().ok())
            .unwrap_or_else(SystemTime::now);
        let mut state = lock(&self.state);
        let pinned = state.pinned.iter().any(|other| other == id);
        let entry = cached(id, text, size, modified, pinned);
        let file = NoteFile {
            summary: entry.summary.clone(),
            text: entry.text.clone(),
        };
        state.notes.insert(id.to_owned(), entry);
        file
    }

    fn forget(&self, id: &str) {
        lock(&self.state).notes.remove(id);
    }

    fn move_pin(&self, from: &str, to: &str) {
        let moved = {
            let mut state = lock(&self.state);
            match state.pinned.iter_mut().find(|pinned| *pinned == from) {
                Some(pinned) => {
                    to.clone_into(pinned);
                    true
                }
                None => false,
            }
        };
        if moved {
            self.save_pins();
        }
    }

    fn save_pins(&self) {
        let Some(file) = &self.saved else {
            return;
        };
        let saved = Saved {
            pinned: lock(&self.state).pinned.clone(),
        };
        let written = serde_json::to_string_pretty(&saved)
            .map_err(|error| error.to_string())
            .and_then(|text| file.write(&text).map_err(|error| error.to_string()));
        if let Err(error) = written {
            log::warn!("could not save the pinned notes: {error}");
        }
    }
}

fn cached(id: &str, text: String, size: u64, modified: SystemTime, pinned: bool) -> Cached {
    let (tasks_done, tasks_total) = markdown::tasks(&text);
    let title = markdown::title(&text).unwrap_or_else(|| {
        let name = id.rsplit('/').next().unwrap_or(id);
        Path::new(name).file_stem().map_or_else(
            || name.to_owned(),
            |stem| stem.to_string_lossy().into_owned(),
        )
    });
    let summary = NoteSummary {
        id: id.to_owned(),
        title,
        excerpt: markdown::excerpt(&text),
        modified_ms: millis(modified),
        tasks_done,
        tasks_total,
        daily: is_daily(id),
        pinned,
    };
    Cached {
        lower: text.to_lowercase(),
        text,
        size,
        modified,
        summary,
    }
}

/// The first line of `text` holding one of `words`, without its Markdown marks (as lists
/// show excerpts), trimmed to about 100 characters around the match.
fn matching_line(text: &str, words: &[String]) -> Option<String> {
    for line in text.lines() {
        let line = markdown::strip_line(line);
        let lower = line.to_lowercase();
        let Some(at) = words.iter().find_map(|word| lower.find(word.as_str())) else {
            continue;
        };
        let chars: Vec<char> = line.chars().collect();
        // The byte offset in the lower-case line is close enough to place the window.
        let at_char = lower[..at].chars().count().min(chars.len());
        let start = at_char.saturating_sub(40);
        let end = (start + 100).min(chars.len());
        let mut snippet: String = chars[start..end].iter().collect();
        if start > 0 {
            snippet.insert(0, '…');
        }
        if end < chars.len() {
            snippet.push('…');
        }
        return Some(snippet);
    }
    None
}

/// Collects the Markdown files under `dir`, skipping hidden entries.
fn walk(root: &Path, dir: &Path, depth: usize, found: &mut Vec<(String, PathBuf, fs::Metadata)>) {
    if depth > MAX_DEPTH || found.len() >= MAX_NOTES {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            walk(root, &path, depth + 1, found);
        } else if (kind.is_file() || kind.is_symlink()) && is_note_file(&path) {
            let Ok(metadata) = fs::metadata(&path) else {
                continue;
            };
            if !metadata.is_file() || metadata.len() > MAX_NOTE_BYTES {
                continue;
            }
            let Ok(relative) = path.strip_prefix(root) else {
                continue;
            };
            let id = relative
                .components()
                .map(|component| component.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            found.push((id, path, metadata));
        }
    }
}
