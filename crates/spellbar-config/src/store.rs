//! A user-editable file kept in memory and in step with the file on disk.

use std::sync::{Arc, Mutex, PoisonError, RwLock, RwLockReadGuard};

use crate::{FileWatch, UserFile};

/// The parsed form of a file that a [`ConfigStore`] keeps.
pub trait ConfigDocument: Default + Send + Sync + 'static {
    /// What the file lists, such as snippets.
    type Entry: Clone + PartialEq + Send + Sync + 'static;

    /// Parses the file's text. Fails only when the file cannot be read at all (invalid
    /// TOML); problems with single entries belong in the document.
    ///
    /// # Errors
    ///
    /// A message that says what is wrong and where.
    fn parse(text: &str) -> Result<Self, String>;

    /// The text to write back.
    fn to_text(&self) -> String;

    /// The entries that could be read, in the order of the file.
    fn entries(&self) -> &[Self::Entry];

    /// Messages about entries that could not be read, to log when the file is loaded.
    fn warnings(&self) -> Vec<String> {
        Vec::new()
    }
}

/// Why a change could not be saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveError<E> {
    /// The change itself is not allowed.
    Edit(E),
    /// The file on disk is not valid; it is left alone until the user fixes it.
    Invalid(String),
    /// The file could not be read or written.
    Io(String),
}

impl<E: std::fmt::Display> std::fmt::Display for SaveError<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Edit(error) => error.fmt(f),
            Self::Invalid(error) => write!(f, "The file has an error; fix it first: {error}"),
            Self::Io(error) => write!(f, "Could not save the file: {error}"),
        }
    }
}

impl<E: std::fmt::Debug + std::fmt::Display> std::error::Error for SaveError<E> {}

struct State<D: ConfigDocument> {
    document: D,
    entries: Arc<[D::Entry]>,
    /// Why the file on disk could not be read; the last good entries stay in use.
    error: Option<String>,
}

type Listener = Box<dyn Fn() + Send + Sync>;

/// A file of entries the user may edit by hand while the app reads and edits it too.
///
/// Reading never loses entries: when the file stops parsing, the last good entries stay in
/// use and [`ConfigStore::error`] says what is wrong, and edits are refused rather than
/// overwriting the user's half-done change. Edits start from the file on disk, so a hand
/// edit the watcher has not picked up yet is never lost. Share it with an `Arc`.
pub struct ConfigStore<D: ConfigDocument> {
    file: UserFile,
    state: RwLock<State<D>>,
    /// Serialises read-modify-write cycles.
    edits: Mutex<()>,
    listeners: RwLock<Vec<Listener>>,
}

impl<D: ConfigDocument> std::fmt::Debug for ConfigStore<D> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConfigStore")
            .field("path", &self.file.path())
            .field("entries", &self.state().entries.len())
            .finish_non_exhaustive()
    }
}

impl<D: ConfigDocument> ConfigStore<D> {
    /// The entries of `file`, read now. A missing file is an empty one.
    pub fn open(file: UserFile) -> Self {
        let store = Self {
            file,
            state: RwLock::new(State {
                document: D::default(),
                entries: Arc::from([]),
                error: None,
            }),
            edits: Mutex::new(()),
            listeners: RwLock::new(Vec::new()),
        };
        match store.file.read() {
            Ok(text) => store.load(text),
            Err(error) => {
                log::warn!("cannot read {}: {error}", store.file.path().display());
                store.set_error(error.to_string());
            }
        }
        store
    }

    /// Follows edits of the file on disk until the returned value is dropped.
    ///
    /// # Errors
    ///
    /// Fails when the file's folder cannot be watched.
    pub fn watch(self: &Arc<Self>) -> std::io::Result<FileWatch> {
        let store = Arc::downgrade(self);
        self.file.watch(move |text| {
            if let Some(store) = store.upgrade() {
                log::info!("{} changed on disk; reloading", store.path().display());
                store.load(text);
            }
        })
    }

    /// Calls `listener` after the entries or anything else in the file changed, or the file
    /// stopped or started parsing.
    pub fn on_change(&self, listener: impl Fn() + Send + Sync + 'static) {
        self.listeners
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Box::new(listener));
    }

    /// The file's path.
    pub fn path(&self) -> &std::path::Path {
        self.file.path()
    }

    /// Every entry, in the order of the file. The same `Arc` until they change, so callers
    /// can cache what they derive from them.
    pub fn entries(&self) -> Arc<[D::Entry]> {
        Arc::clone(&self.state().entries)
    }

    /// Reads the last good document.
    pub fn read<T>(&self, read: impl FnOnce(&D) -> T) -> T {
        read(&self.state().document)
    }

    /// Why the file on disk cannot be read, if it cannot.
    pub fn error(&self) -> Option<String> {
        self.state().error.clone()
    }

    /// Reads the file from disk, applies `change` and writes the result.
    ///
    /// # Errors
    ///
    /// Fails, writing nothing, when the file cannot be read or parsed, `change` fails, or
    /// the result cannot be written.
    pub fn edit<T, E>(
        &self,
        change: impl FnOnce(&mut D) -> Result<T, E>,
    ) -> Result<T, SaveError<E>> {
        let _edit = self.edits.lock().unwrap_or_else(PoisonError::into_inner);
        let text = self
            .file
            .read()
            .map_err(|error| SaveError::Io(error.to_string()))?;
        let mut document = match text {
            Some(text) => D::parse(&text).map_err(SaveError::Invalid)?,
            None => D::default(),
        };
        let result = change(&mut document).map_err(SaveError::Edit)?;
        self.file
            .write(&document.to_text())
            .map_err(|error| SaveError::Io(error.to_string()))?;
        self.replace(document);
        Ok(result)
    }

    /// The file's text as it is on disk, comments and all; empty when there is no file yet.
    ///
    /// # Errors
    ///
    /// Fails when the file exists but cannot be read.
    pub fn source(&self) -> std::io::Result<String> {
        Ok(self.file.read()?.unwrap_or_default())
    }

    /// Replaces the whole file with `text`, as typed in an editor.
    ///
    /// # Errors
    ///
    /// [`SaveError::Invalid`] with the parser's message, writing nothing, when `text` cannot
    /// be read at all (problems with single entries are kept and reported as usual);
    /// [`SaveError::Io`] when it cannot be written.
    pub fn save_source(&self, text: &str) -> Result<(), SaveError<std::convert::Infallible>> {
        let _edit = self.edits.lock().unwrap_or_else(PoisonError::into_inner);
        let document = D::parse(text).map_err(SaveError::Invalid)?;
        self.file
            .write(text)
            .map_err(|error| SaveError::Io(error.to_string()))?;
        self.replace(document);
        Ok(())
    }

    /// Takes the file's new text: `None` when it was deleted.
    pub fn load(&self, text: Option<String>) {
        let parsed = match text {
            None => D::default(),
            Some(text) => match D::parse(&text) {
                Ok(document) => document,
                Err(error) => {
                    log::warn!("cannot read {}: {error}", self.file.path().display());
                    self.set_error(error);
                    return;
                }
            },
        };
        for warning in parsed.warnings() {
            log::warn!("{}: {warning}", self.file.path().display());
        }
        self.replace(parsed);
    }

    fn replace(&self, document: D) {
        {
            let mut state = self.state.write().unwrap_or_else(PoisonError::into_inner);
            if state.error.is_some() || *state.entries != *document.entries() {
                state.entries = Arc::from(document.entries());
            }
            // Same entries keep their `Arc`, so search indexes built from them stay valid.
            state.document = document;
            state.error = None;
        }
        self.notify();
    }

    fn set_error(&self, error: String) {
        self.state
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .error = Some(error);
        self.notify();
    }

    fn notify(&self) {
        for listener in self
            .listeners
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
        {
            listener();
        }
    }

    fn state(&self) -> RwLockReadGuard<'_, State<D>> {
        self.state.read().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// One entry per line; a line `!` does not parse.
    #[derive(Default)]
    struct Lines(Vec<String>);

    impl ConfigDocument for Lines {
        type Entry = String;

        fn parse(text: &str) -> Result<Self, String> {
            if text.lines().any(|line| line == "!") {
                return Err("a `!` line".into());
            }
            Ok(Self(text.lines().map(ToOwned::to_owned).collect()))
        }

        fn to_text(&self) -> String {
            let mut text = self.0.join("\n");
            text.push('\n');
            text
        }

        fn entries(&self) -> &[String] {
            &self.0
        }
    }

    fn temp_file(name: &str) -> (PathBuf, UserFile) {
        let dir =
            std::env::temp_dir().join(format!("spellbar-config-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("lines.txt");
        (dir, UserFile::new(path))
    }

    fn push(line: &str) -> impl FnOnce(&mut Lines) -> Result<(), String> + '_ {
        move |lines: &mut Lines| {
            if line.is_empty() {
                return Err("empty".into());
            }
            lines.0.push(line.to_owned());
            Ok(())
        }
    }

    #[test]
    fn edits_are_saved_and_announced() {
        let (dir, file) = temp_file("edits");
        let store = ConfigStore::<Lines>::open(file.clone());
        let changes = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&changes);
        store.on_change(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        });
        store.edit(push("a")).expect("saved");
        assert_eq!(&*store.entries(), ["a".to_owned()]);
        assert_eq!(changes.load(Ordering::Relaxed), 1);
        assert_eq!(store.edit(push("")), Err(SaveError::Edit("empty".into())));
        assert_eq!(changes.load(Ordering::Relaxed), 1);
        // Another store over the same file sees it.
        assert_eq!(ConfigStore::<Lines>::open(file).entries().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_broken_file_keeps_the_last_entries_and_is_not_overwritten() {
        let (dir, file) = temp_file("broken");
        let store = ConfigStore::<Lines>::open(file.clone());
        store.edit(push("a")).expect("saved");
        std::fs::write(file.path(), "a\n!\n").expect("broken by hand");
        store.load(file.read().expect("readable"));
        assert_eq!(store.entries().len(), 1);
        assert_eq!(store.error().as_deref(), Some("a `!` line"));
        assert!(matches!(store.edit(push("b")), Err(SaveError::Invalid(_))));
        assert_eq!(
            std::fs::read_to_string(file.path()).expect("readable"),
            "a\n!\n"
        );
        store.load(Some("a\n".into()));
        assert_eq!(store.error(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn edits_start_from_the_file_on_disk() {
        let (dir, file) = temp_file("disk");
        let store = ConfigStore::<Lines>::open(file.clone());
        store.edit(push("a")).expect("saved");
        std::fs::write(file.path(), "a\nby hand\n").expect("edited by hand");
        store.edit(push("b")).expect("saved");
        assert_eq!(
            std::fs::read_to_string(file.path()).expect("readable"),
            "a\nby hand\nb\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_source_is_saved_as_typed_only_when_it_parses() {
        let (dir, file) = temp_file("source");
        let store = ConfigStore::<Lines>::open(file.clone());
        assert_eq!(store.source().expect("no file yet"), "");
        store.save_source("a\nb").expect("saved");
        assert_eq!(store.source().expect("readable"), "a\nb");
        assert_eq!(&*store.entries(), ["a".to_owned(), "b".to_owned()]);
        assert_eq!(
            store.save_source("a\n!\n"),
            Err(SaveError::Invalid("a `!` line".into()))
        );
        assert_eq!(store.source().expect("readable"), "a\nb");
        assert_eq!(store.entries().len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unchanged_entries_keep_their_arc() {
        let (dir, file) = temp_file("arc");
        let store = ConfigStore::<Lines>::open(file);
        store.load(Some("a\n".into()));
        let before = store.entries();
        store.load(Some("a\n".into()));
        assert!(Arc::ptr_eq(&before, &store.entries()));
        store.load(Some("b\n".into()));
        assert!(!Arc::ptr_eq(&before, &store.entries()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
