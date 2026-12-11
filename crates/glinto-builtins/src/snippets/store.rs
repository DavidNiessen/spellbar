//! The snippets of the snippets file, kept in memory and in step with the file on disk.

use std::sync::{Arc, Mutex, PoisonError, RwLock, RwLockReadGuard};

use glinto_config::{FileWatch, UserFile};

use super::file::{EditError, ExpansionSettings, Problem, Snippet, SnippetFields, SnippetFile};

/// Why a change could not be saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// The change itself is not allowed.
    Edit(EditError),
    /// The file on disk is not valid TOML; it is left alone until the user fixes it.
    Invalid(String),
    /// The file could not be read or written.
    Io(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Edit(error) => error.fmt(f),
            Self::Invalid(error) => {
                write!(f, "The snippets file has an error; fix it first: {error}")
            }
            Self::Io(error) => write!(f, "Could not save the snippets: {error}"),
        }
    }
}

impl From<EditError> for StoreError {
    fn from(error: EditError) -> Self {
        Self::Edit(error)
    }
}

/// What an import did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// Snippets added.
    pub added: usize,
    /// Snippets skipped because one with the same name and text exists.
    pub duplicates: usize,
    /// Snippets added without their keyword, because another snippet has it.
    pub keywords_dropped: usize,
    /// Entries that could not be read.
    pub invalid: usize,
}

struct State {
    file: SnippetFile,
    snippets: Arc<[Snippet]>,
    /// Why the file on disk could not be read; the last good snippets stay in use.
    error: Option<String>,
}

type Listener = Box<dyn Fn() + Send + Sync>;

/// The user's snippets. Share it with an `Arc`.
pub struct SnippetStore {
    file: UserFile,
    state: RwLock<State>,
    /// Serialises read-modify-write cycles.
    edits: Mutex<()>,
    listeners: RwLock<Vec<Listener>>,
}

impl std::fmt::Debug for SnippetStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SnippetStore")
            .field("path", &self.file.path())
            .field("snippets", &self.state().snippets.len())
            .finish_non_exhaustive()
    }
}

impl SnippetStore {
    /// The snippets of `file`, read now. A missing file is an empty one.
    pub fn open(file: UserFile) -> Arc<Self> {
        let store = Arc::new(Self {
            file,
            state: RwLock::new(State {
                file: SnippetFile::default(),
                snippets: Arc::from([]),
                error: None,
            }),
            edits: Mutex::new(()),
            listeners: RwLock::new(Vec::new()),
        });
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
                log::info!("snippets file changed on disk; reloading");
                store.load(text);
            }
        })
    }

    /// Calls `listener` after the snippets or settings changed.
    pub fn on_change(&self, listener: impl Fn() + Send + Sync + 'static) {
        self.listeners
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Box::new(listener));
    }

    /// The path of the snippets file.
    pub fn path(&self) -> &std::path::Path {
        self.file.path()
    }

    /// Every snippet, in the order of the file. The same `Arc` until they change.
    pub fn snippets(&self) -> Arc<[Snippet]> {
        Arc::clone(&self.state().snippets)
    }

    /// The expansion settings.
    pub fn settings(&self) -> ExpansionSettings {
        self.state().file.settings().clone()
    }

    /// What is wrong with the file: an error that keeps it from being read at all, or
    /// problems with single entries.
    pub fn problems(&self) -> Vec<Problem> {
        let state = self.state();
        match &state.error {
            Some(error) => vec![Problem {
                entry: None,
                message: error.clone(),
            }],
            None => state.file.problems().to_vec(),
        }
    }

    /// The snippet with this identifier.
    pub fn get(&self, id: &str) -> Option<Snippet> {
        self.state().snippets.iter().find(|s| s.id == id).cloned()
    }

    /// The snippet a `{snippet name="..."}` placeholder means: by name, ignoring case, else
    /// by keyword, else by identifier.
    pub fn find(&self, name: &str) -> Option<Snippet> {
        let state = self.state();
        let snippets = &state.snippets;
        snippets
            .iter()
            .find(|s| s.name.to_lowercase() == name.to_lowercase())
            .or_else(|| snippets.iter().find(|s| s.keyword.as_deref() == Some(name)))
            .or_else(|| snippets.iter().find(|s| s.id == name))
            .cloned()
    }

    /// Adds a snippet.
    ///
    /// # Errors
    ///
    /// See [`StoreError`].
    pub fn add(&self, fields: &SnippetFields) -> Result<Snippet, StoreError> {
        self.edit(|file| file.add(fields).map_err(StoreError::from))
    }

    /// Changes a snippet's name, keyword and text.
    ///
    /// # Errors
    ///
    /// See [`StoreError`].
    pub fn update(&self, id: &str, fields: &SnippetFields) -> Result<Snippet, StoreError> {
        self.edit(|file| file.update(id, fields).map_err(StoreError::from))
    }

    /// Deletes a snippet.
    ///
    /// # Errors
    ///
    /// See [`StoreError`].
    pub fn remove(&self, id: &str) -> Result<Snippet, StoreError> {
        self.edit(|file| file.remove(id).map_err(StoreError::from))
    }

    /// Adds every snippet of `entries` that is not there yet.
    ///
    /// # Errors
    ///
    /// See [`StoreError`]; nothing is added then.
    pub fn import(&self, entries: &[SnippetFields]) -> Result<ImportReport, StoreError> {
        self.edit(|file| {
            let mut report = ImportReport::default();
            for entry in entries {
                let duplicate = file
                    .snippets()
                    .iter()
                    .any(|s| s.name == entry.name.trim() && s.text == entry.text);
                if duplicate {
                    report.duplicates += 1;
                    continue;
                }
                match file.add(entry) {
                    Ok(_) => report.added += 1,
                    Err(EditError::Field("keyword", _)) => {
                        let without = SnippetFields {
                            keyword: String::new(),
                            ..entry.clone()
                        };
                        match file.add(&without) {
                            Ok(_) => {
                                report.added += 1;
                                report.keywords_dropped += 1;
                            }
                            Err(_) => report.invalid += 1,
                        }
                    }
                    Err(_) => report.invalid += 1,
                }
            }
            Ok(report)
        })
    }

    /// Reads the file from disk, applies `change` and writes the result.
    fn edit<T>(
        &self,
        change: impl FnOnce(&mut SnippetFile) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        let _edit = self.edits.lock().unwrap_or_else(PoisonError::into_inner);
        // Start from the file on disk, not memory: a hand edit the watcher has not picked up
        // yet must not be overwritten.
        let text = self
            .file
            .read()
            .map_err(|error| StoreError::Io(error.to_string()))?;
        let mut file = match text {
            Some(text) => SnippetFile::parse(&text).map_err(StoreError::Invalid)?,
            None => SnippetFile::default(),
        };
        let result = change(&mut file)?;
        self.file
            .write(&file.to_text())
            .map_err(|error| StoreError::Io(error.to_string()))?;
        self.replace(file);
        Ok(result)
    }

    /// Takes the file's new text.
    fn load(&self, text: Option<String>) {
        let parsed = match text {
            None => SnippetFile::default(),
            Some(text) => match SnippetFile::parse(&text) {
                Ok(file) => file,
                Err(error) => {
                    log::warn!("cannot read {}: {error}", self.file.path().display());
                    self.set_error(error);
                    return;
                }
            },
        };
        for problem in parsed.problems() {
            log::warn!("{}: {problem}", self.file.path().display());
        }
        self.replace(parsed);
    }

    fn replace(&self, file: SnippetFile) {
        {
            let mut state = self.state.write().unwrap_or_else(PoisonError::into_inner);
            if state.error.is_none() && state.file.snippets() == file.snippets() {
                // Same snippets: keep the `Arc` so search indexes stay valid.
                state.file = file;
            } else {
                state.snippets = Arc::from(file.snippets());
                state.file = file;
            }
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

    fn state(&self) -> RwLockReadGuard<'_, State> {
        self.state.read().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn temp_file(name: &str) -> (PathBuf, UserFile) {
        let dir =
            std::env::temp_dir().join(format!("glinto-snippets-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("snippets.toml");
        (dir, UserFile::new(path))
    }

    fn fields(name: &str, keyword: &str, text: &str) -> SnippetFields {
        SnippetFields {
            name: name.into(),
            keyword: keyword.into(),
            text: text.into(),
        }
    }

    #[test]
    fn edits_are_saved_and_announced() {
        let (dir, file) = temp_file("edits");
        let store = SnippetStore::open(file.clone());
        let changes = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&changes);
        store.on_change(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        });
        let added = store
            .add(&fields("Signature", ";sig", "Best"))
            .expect("added");
        assert_eq!(store.snippets().len(), 1);
        assert_eq!(changes.load(Ordering::Relaxed), 1);
        assert_eq!(
            store.find("signature").map(|s| s.id),
            Some(added.id.clone())
        );
        assert_eq!(store.find(";sig").map(|s| s.id), Some(added.id.clone()));

        // Another store over the same file sees it.
        let other = SnippetStore::open(file);
        assert_eq!(other.snippets().len(), 1);

        store.remove(&added.id).expect("removed");
        assert!(store.snippets().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_broken_file_keeps_the_last_snippets_and_is_not_overwritten() {
        let (dir, file) = temp_file("broken");
        let store = SnippetStore::open(file.clone());
        store.add(&fields("A", "", "a")).expect("added");
        std::fs::write(file.path(), "[[snippets]\n").expect("broken by hand");
        store.load(file.read().expect("readable"));
        assert_eq!(store.snippets().len(), 1);
        assert_eq!(store.problems().len(), 1);
        assert!(matches!(
            store.add(&fields("B", "", "b")),
            Err(StoreError::Invalid(_))
        ));
        assert_eq!(
            std::fs::read_to_string(file.path()).expect("readable"),
            "[[snippets]\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unchanged_snippets_keep_their_arc() {
        let (dir, file) = temp_file("arc");
        let store = SnippetStore::open(file.clone());
        store.add(&fields("A", "", "a")).expect("added");
        let before = store.snippets();
        let text = std::fs::read_to_string(file.path()).expect("readable");
        store.load(Some(format!("{text}\n# a comment\n")));
        assert!(Arc::ptr_eq(&before, &store.snippets()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn imports_skip_duplicates_and_taken_keywords() {
        let (dir, file) = temp_file("import");
        let store = SnippetStore::open(file);
        store.add(&fields("A", ";a", "a")).expect("added");
        let report = store
            .import(&[
                fields("A", ";a", "a"),
                fields("B", ";a", "b"),
                fields("C", "", "c"),
                fields("", "", "d"),
            ])
            .expect("imported");
        assert_eq!(
            report,
            ImportReport {
                added: 2,
                duplicates: 1,
                keywords_dropped: 1,
                invalid: 1,
            }
        );
        assert_eq!(store.snippets().len(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
