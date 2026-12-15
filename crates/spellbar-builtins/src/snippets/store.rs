//! The snippets of the snippets file, kept in memory and in step with the file on disk.

use std::sync::Arc;

use spellbar_config::{ConfigStore, FileWatch, SaveError, UserFile};

use super::file::{EditError, ExpansionSettings, Problem, Snippet, SnippetFields, SnippetFile};

/// Why a change could not be saved.
pub type StoreError = SaveError<EditError>;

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

/// The user's snippets. Share it with an `Arc`.
#[derive(Debug)]
pub struct SnippetStore {
    store: Arc<ConfigStore<SnippetFile>>,
}

impl SnippetStore {
    /// The snippets of `file`, read now. A missing file is an empty one.
    pub fn open(file: UserFile) -> Arc<Self> {
        Arc::new(Self {
            store: Arc::new(ConfigStore::open(file)),
        })
    }

    /// Follows edits of the file on disk until the returned value is dropped.
    ///
    /// # Errors
    ///
    /// Fails when the file's folder cannot be watched.
    pub fn watch(&self) -> std::io::Result<FileWatch> {
        self.store.watch()
    }

    /// Calls `listener` after the snippets or settings changed.
    pub fn on_change(&self, listener: impl Fn() + Send + Sync + 'static) {
        self.store.on_change(listener);
    }

    /// The path of the snippets file.
    pub fn path(&self) -> &std::path::Path {
        self.store.path()
    }

    /// The file's text as it is on disk; empty when there is none yet.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be read.
    pub fn source(&self) -> std::io::Result<String> {
        self.store.source()
    }

    /// Replaces the whole file with `text`, as typed in an editor, when it parses.
    ///
    /// # Errors
    ///
    /// See [`ConfigStore::save_source`].
    pub fn save_source(&self, text: &str) -> Result<(), SaveError<std::convert::Infallible>> {
        self.store.save_source(text)
    }

    /// Every snippet, in the order of the file. The same `Arc` until they change.
    pub fn snippets(&self) -> Arc<[Snippet]> {
        self.store.entries()
    }

    /// The expansion settings.
    pub fn settings(&self) -> ExpansionSettings {
        self.store.read(|file| file.settings().clone())
    }

    /// What is wrong with the file: an error that keeps it from being read at all, or
    /// problems with single entries.
    pub fn problems(&self) -> Vec<Problem> {
        match self.store.error() {
            Some(error) => vec![Problem::file(error)],
            None => self.store.read(|file| file.problems().to_vec()),
        }
    }

    /// The snippet with this identifier.
    pub fn get(&self, id: &str) -> Option<Snippet> {
        self.snippets().iter().find(|s| s.id == id).cloned()
    }

    /// The snippet a `{snippet name="..."}` placeholder means: by name, ignoring case, else
    /// by keyword, else by identifier.
    pub fn find(&self, name: &str) -> Option<Snippet> {
        let snippets = self.snippets();
        let lower = name.to_lowercase();
        snippets
            .iter()
            .find(|s| s.name.to_lowercase() == lower)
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
        self.store.edit(|file| file.add(fields))
    }

    /// Changes a snippet's name, keyword and text.
    ///
    /// # Errors
    ///
    /// See [`StoreError`].
    pub fn update(&self, id: &str, fields: &SnippetFields) -> Result<Snippet, StoreError> {
        self.store.edit(|file| file.update(id, fields))
    }

    /// Deletes a snippet.
    ///
    /// # Errors
    ///
    /// See [`StoreError`].
    pub fn remove(&self, id: &str) -> Result<Snippet, StoreError> {
        self.store.edit(|file| file.remove(id))
    }

    /// Adds every snippet of `entries` that is not there yet.
    ///
    /// # Errors
    ///
    /// See [`StoreError`]; nothing is added then.
    pub fn import(&self, entries: &[SnippetFields]) -> Result<ImportReport, StoreError> {
        self.store.edit(|file| {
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
            Ok::<_, EditError>(report)
        })
    }

    #[cfg(test)]
    fn load(&self, text: Option<String>) {
        self.store.load(text);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn temp_file(name: &str) -> (PathBuf, UserFile) {
        let dir =
            std::env::temp_dir().join(format!("spellbar-snippets-{name}-{}", std::process::id()));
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
