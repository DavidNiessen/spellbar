//! A recording [`SnippetHost`] and snippets over a temporary file, for tests.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use spellbar_config::UserFile;

use super::{SnippetFields, SnippetHost, SnippetStore, Snippets};

/// What a snippet asked of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Call {
    HideBar,
    Hud(String),
    Failure(String),
    Copy(String),
    Insert(String, Option<usize>),
    DeleteBackwards(usize),
    ShowView(String),
}

/// Records every call; [`FakeHost::focused`] says whether the app's own window is in front,
/// and [`FakeHost::fail_insert`] makes inserting fail after it is recorded.
#[derive(Debug, Default)]
pub(crate) struct FakeHost {
    pub calls: Mutex<Vec<Call>>,
    pub focused: bool,
    pub fail_insert: bool,
}

impl FakeHost {
    pub fn calls(&self) -> Vec<Call> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn record(&self, call: Call) {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(call);
    }
}

impl SnippetHost for FakeHost {
    fn hide_bar(&self) {
        self.record(Call::HideBar);
    }

    fn show_hud(&self, message: &str) {
        self.record(Call::Hud(message.to_owned()));
    }

    fn show_failure(&self, message: &str) {
        self.record(Call::Failure(message.to_owned()));
    }

    fn copy(&self, text: &str) -> Result<(), String> {
        self.record(Call::Copy(text.to_owned()));
        Ok(())
    }

    fn insert(&self, text: &str, caret: Option<usize>) -> Result<(), String> {
        self.record(Call::Insert(text.to_owned(), caret));
        if self.fail_insert {
            return Err("the target refused the text".into());
        }
        Ok(())
    }

    fn selection(&self) -> Option<String> {
        Some("selected".into())
    }

    fn delete_backwards(&self, count: usize) -> Result<(), String> {
        self.record(Call::DeleteBackwards(count));
        Ok(())
    }

    fn show_view(&self, view: Box<dyn spellbar_core::ViewController>) {
        self.record(Call::ShowView(view.title()));
    }

    fn has_focus(&self) -> bool {
        self.focused
    }
}

/// A temporary folder that is removed when dropped.
pub(crate) struct TempDir(pub PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Snippets with `entries`, saved in a new temporary file, and the host they report to.
pub(crate) fn snippets_with(
    name: &str,
    host: FakeHost,
    entries: &[(&str, &str, &str)],
) -> (Arc<Snippets>, Arc<FakeHost>, TempDir) {
    let dir = std::env::temp_dir().join(format!(
        "spellbar-snippets-test-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let store = SnippetStore::open(UserFile::new(dir.join("snippets.toml")));
    for &(name, keyword, text) in entries {
        store
            .add(&SnippetFields {
                name: name.into(),
                keyword: keyword.into(),
                text: text.into(),
            })
            .expect("a valid snippet");
    }
    let host = Arc::new(host);
    let snippets = Snippets::new(store, Arc::clone(&host) as Arc<dyn SnippetHost>, None);
    (snippets, host, TempDir(dir))
}
