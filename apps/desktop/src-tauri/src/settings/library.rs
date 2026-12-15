//! The settings window's editors of snippets and quicklinks (SET-5): their files read
//! through the same stores and parsers the bar uses, and changed through the same edits,
//! which keep comments and settings the editor does not show.

use std::convert::Infallible;

use serde::{Deserialize, Serialize};
use spellbar_builtins::quicklinks::{self, Quicklink, QuicklinkFields};
use spellbar_builtins::snippets::{self, Snippet, SnippetFields, SnippetStore};
use spellbar_config::SaveError;
use tauri::State;

use crate::error::CommandError;
use crate::state::AppState;

/// A snippet as the editor shows it.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SnippetEntry {
    /// Its identifier in the file.
    pub id: String,
    pub name: String,
    /// Empty for none.
    pub keyword: String,
    pub text: String,
    /// What went wrong reading it, such as a keyword that was dropped.
    pub problem: Option<String>,
}

/// The snippets file for the editor.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SnippetsDocument {
    /// Where the file is.
    pub path: String,
    /// The file's text, for the file view.
    pub source: String,
    /// The snippets that could be read, in the order of the file.
    pub snippets: Vec<SnippetEntry>,
    /// What is wrong with the file or its entries, for the user.
    pub problems: Vec<String>,
    /// The placeholders a snippet's text may use, shown under the text field.
    pub help: String,
}

/// A new or changed snippet, as typed.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SnippetInput {
    pub name: String,
    pub keyword: String,
    pub text: String,
}

/// A quicklink as the editor shows it.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct QuicklinkEntry {
    pub id: String,
    pub name: String,
    pub link: String,
    /// The application's identifier; empty for the default application.
    pub open_with: String,
    /// An emoji; empty for the icon of the link or app.
    pub icon: String,
}

/// An application a quicklink can open with.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct QuicklinkApp {
    /// What `openWith` holds.
    pub value: String,
    pub name: String,
}

/// The quicklinks file for the editor.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct QuicklinksDocument {
    pub path: String,
    pub source: String,
    pub quicklinks: Vec<QuicklinkEntry>,
    pub problems: Vec<String>,
    /// How a link is written, shown under the link field.
    pub help: String,
    /// The installed applications, by name.
    pub apps: Vec<QuicklinkApp>,
}

/// A new or changed quicklink, as typed.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct QuicklinkInput {
    pub name: String,
    pub link: String,
    /// Empty for the default application.
    pub open_with: String,
    pub icon: String,
}

/// What saving from an editor did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LibrarySave {
    /// Saved; the entry's identifier (empty after saving the whole file).
    Saved { id: String },
    /// Nothing was saved: what to fix, and in which field (`None` for the form or file as a
    /// whole).
    Invalid {
        field: Option<String>,
        message: String,
    },
}

impl LibrarySave {
    fn invalid(field: Option<&str>, message: impl Into<String>) -> Self {
        Self::Invalid {
            field: field.map(ToOwned::to_owned),
            message: message.into(),
        }
    }
}

fn snippet_store(state: &AppState) -> Result<&std::sync::Arc<SnippetStore>, CommandError> {
    state
        .snippets
        .as_ref()
        .map(|runtime| &runtime.store)
        .ok_or_else(|| CommandError::Unsupported("Snippets are not available".into()))
}

fn quicklink_store(
    state: &AppState,
) -> Result<&std::sync::Arc<quicklinks::QuicklinkStore>, CommandError> {
    state
        .quicklinks
        .as_ref()
        .map(|runtime| runtime.quicklinks.store())
        .ok_or_else(|| CommandError::Unsupported("Quicklinks are not available".into()))
}

/// What a store's refusal means for the editor.
fn refusal<E: std::fmt::Display>(
    error: SaveError<E>,
    field: impl FnOnce(&E) -> Option<&'static str>,
) -> LibrarySave {
    match error {
        SaveError::Edit(edit) => LibrarySave::invalid(field(&edit), edit.to_string()),
        other => LibrarySave::invalid(None, other.to_string()),
    }
}

/// What saving a whole file did.
fn source_saved(result: Result<(), SaveError<Infallible>>) -> LibrarySave {
    match result {
        Ok(()) => LibrarySave::Saved { id: String::new() },
        Err(SaveError::Invalid(message)) => LibrarySave::invalid(None, message),
        Err(other) => LibrarySave::invalid(None, other.to_string()),
    }
}

fn snippets_document_of(store: &SnippetStore) -> Result<SnippetsDocument, CommandError> {
    let problems = store.problems();
    let problem_of = |snippet: &Snippet| {
        problems
            .iter()
            .find(|problem| problem.snippet_id.as_deref() == Some(snippet.id.as_str()))
            .map(|problem| problem.message.clone())
    };
    Ok(SnippetsDocument {
        path: store.path().display().to_string(),
        source: store
            .source()
            .map_err(|error| CommandError::Failed(error.to_string()))?,
        snippets: store
            .snippets()
            .iter()
            .map(|snippet| SnippetEntry {
                id: snippet.id.clone(),
                name: snippet.name.clone(),
                keyword: snippet.keyword.clone().unwrap_or_default(),
                text: snippet.text.clone(),
                problem: problem_of(snippet),
            })
            .collect(),
        problems: problems.iter().map(ToString::to_string).collect(),
        help: snippets::PLACEHOLDER_HELP.to_owned(),
    })
}

/// Adds a snippet (`id` is `None`) or changes one, checking its placeholders first.
fn save_snippet(store: &SnippetStore, id: Option<&str>, input: SnippetInput) -> LibrarySave {
    if let Some(message) = snippets::placeholder_problem(&input.text) {
        return LibrarySave::invalid(Some("text"), message);
    }
    let fields = SnippetFields {
        name: input.name,
        keyword: input.keyword,
        text: input.text,
    };
    let saved = match id {
        None => store.add(&fields),
        Some(id) => store.update(id, &fields),
    };
    match saved {
        Ok(snippet) => LibrarySave::Saved { id: snippet.id },
        Err(error) => refusal(error, |edit| match edit {
            snippets::file::EditError::Field(field, _) => Some(*field),
            _ => None,
        }),
    }
}

fn quicklinks_document_of(
    store: &quicklinks::QuicklinkStore,
    problems: &[quicklinks::Problem],
    apps: Vec<QuicklinkApp>,
) -> Result<QuicklinksDocument, CommandError> {
    Ok(QuicklinksDocument {
        path: store.path().display().to_string(),
        source: store
            .source()
            .map_err(|error| CommandError::Failed(error.to_string()))?,
        quicklinks: store.entries().iter().map(quicklink_entry).collect(),
        problems: problems.iter().map(ToString::to_string).collect(),
        help: quicklinks::LINK_HELP.to_owned(),
        apps,
    })
}

fn quicklink_entry(quicklink: &Quicklink) -> QuicklinkEntry {
    QuicklinkEntry {
        id: quicklink.id.clone(),
        name: quicklink.name.clone(),
        link: quicklink.link.clone(),
        open_with: quicklink.open_with.clone().unwrap_or_default(),
        icon: quicklink.icon.clone().unwrap_or_default(),
    }
}

/// Adds a quicklink (`id` is `None`) or changes one.
fn save_quicklink(
    store: &quicklinks::QuicklinkStore,
    id: Option<&str>,
    input: QuicklinkInput,
) -> LibrarySave {
    let fields = QuicklinkFields {
        name: input.name,
        link: input.link,
        open_with: input.open_with,
        icon: input.icon,
    };
    let saved = match id {
        None => store.edit(|file| file.add(&fields)),
        Some(id) => store.edit(|file| file.update(id, &fields)),
    };
    match saved {
        Ok(quicklink) => LibrarySave::Saved { id: quicklink.id },
        Err(error) => refusal(error, |edit| match edit {
            quicklinks::EditError::Field(field, _) => Some(*field),
            quicklinks::EditError::List(_) => None,
        }),
    }
}

/// The snippets file and its snippets.
#[tauri::command]
pub async fn snippets_document(
    state: State<'_, AppState>,
) -> Result<SnippetsDocument, CommandError> {
    snippets_document_of(snippet_store(&state)?)
}

/// Adds a snippet (`id` is `null`) or changes snippet `id`.
#[tauri::command]
pub async fn snippets_save(
    state: State<'_, AppState>,
    id: Option<String>,
    input: SnippetInput,
) -> Result<LibrarySave, CommandError> {
    Ok(save_snippet(snippet_store(&state)?, id.as_deref(), input))
}

/// Deletes snippet `id`.
#[tauri::command]
pub async fn snippets_delete(state: State<'_, AppState>, id: String) -> Result<(), CommandError> {
    snippet_store(&state)?
        .remove(&id)
        .map(drop)
        .map_err(|error| CommandError::Failed(error.to_string()))
}

/// Saves the snippets file as typed in the file view, when it can be read.
#[tauri::command]
pub async fn snippets_save_source(
    state: State<'_, AppState>,
    source: String,
) -> Result<LibrarySave, CommandError> {
    Ok(source_saved(snippet_store(&state)?.save_source(&source)))
}

/// The quicklinks file, its quicklinks and the applications they can open with.
#[tauri::command]
pub async fn quicklinks_document(
    state: State<'_, AppState>,
) -> Result<QuicklinksDocument, CommandError> {
    let runtime = state
        .quicklinks
        .as_ref()
        .ok_or_else(|| CommandError::Unsupported("Quicklinks are not available".into()))?;
    let mut apps: Vec<QuicklinkApp> = state
        .apps
        .entries()
        .into_iter()
        .map(|entry| QuicklinkApp {
            value: entry.id.to_string(),
            name: entry.name,
        })
        .collect();
    apps.sort_by_cached_key(|app| app.name.to_lowercase());
    apps.dedup_by(|a, b| a.value == b.value);
    quicklinks_document_of(
        runtime.quicklinks.store(),
        &runtime.quicklinks.problems(),
        apps,
    )
}

/// Adds a quicklink (`id` is `null`) or changes quicklink `id`.
#[tauri::command]
pub async fn quicklinks_save(
    state: State<'_, AppState>,
    id: Option<String>,
    input: QuicklinkInput,
) -> Result<LibrarySave, CommandError> {
    Ok(save_quicklink(
        quicklink_store(&state)?,
        id.as_deref(),
        input,
    ))
}

/// Deletes quicklink `id`.
#[tauri::command]
pub async fn quicklinks_delete(state: State<'_, AppState>, id: String) -> Result<(), CommandError> {
    quicklink_store(&state)?
        .edit(|file| file.remove(&id))
        .map(drop)
        .map_err(|error| CommandError::Failed(error.to_string()))
}

/// Saves the quicklinks file as typed in the file view, when it can be read.
#[tauri::command]
pub async fn quicklinks_save_source(
    state: State<'_, AppState>,
    source: String,
) -> Result<LibrarySave, CommandError> {
    Ok(source_saved(quicklink_store(&state)?.save_source(&source)))
}

#[cfg(test)]
mod tests {
    use spellbar_config::{ConfigStore, UserFile};

    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("spellbar-library-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp folder");
        dir
    }

    fn snippet(name: &str, keyword: &str, text: &str) -> SnippetInput {
        SnippetInput {
            name: name.into(),
            keyword: keyword.into(),
            text: text.into(),
        }
    }

    #[test]
    fn snippets_are_added_changed_and_refused_by_field() {
        let dir = temp("snippets");
        let path = dir.join("snippets.toml");
        std::fs::write(&path, "# my snippets\n").expect("written");
        let store = SnippetStore::open(UserFile::new(&path));

        let LibrarySave::Saved { id } = save_snippet(&store, None, snippet("Sig", ";sig", "Bye"))
        else {
            panic!("a good snippet is saved");
        };
        assert_eq!(
            save_snippet(&store, None, snippet("Other", ";sig", "Hi")),
            LibrarySave::invalid(Some("keyword"), "“Sig” already uses this keyword")
        );
        assert!(matches!(
            save_snippet(&store, None, snippet("Date", "", "{date format=%Y}")),
            LibrarySave::Invalid { field: Some(field), .. } if field == "text"
        ));
        assert!(matches!(
            save_snippet(&store, None, snippet(" ", "", "x")),
            LibrarySave::Invalid { field: Some(field), .. } if field == "name"
        ));
        assert!(matches!(
            save_snippet(&store, Some(&id), snippet("Signature", ";sig", "Best")),
            LibrarySave::Saved { .. }
        ));

        let document = snippets_document_of(&store).expect("readable");
        assert_eq!(document.snippets.len(), 1);
        assert_eq!(document.snippets[0].name, "Signature");
        assert!(
            document.source.starts_with("# my snippets"),
            "comments stay"
        );
        assert!(!document.help.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_whole_file_is_saved_only_when_it_parses() {
        let dir = temp("snippet-source");
        let path = dir.join("snippets.toml");
        let store = SnippetStore::open(UserFile::new(&path));
        let good = "[[snippets]]\nname = \"A\"\ntext = \"a\"\n";
        assert!(matches!(
            source_saved(store.save_source(good)),
            LibrarySave::Saved { .. }
        ));
        assert!(matches!(
            source_saved(store.save_source("[[snippets]\n")),
            LibrarySave::Invalid { field: None, .. }
        ));
        assert_eq!(std::fs::read_to_string(&path).expect("kept"), good);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn quicklinks_are_added_and_refused_by_field() {
        let dir = temp("quicklinks");
        let store: quicklinks::QuicklinkStore =
            ConfigStore::open(UserFile::new(dir.join("quicklinks.toml")));
        let input = |name: &str, link: &str| QuicklinkInput {
            name: name.into(),
            link: link.into(),
            open_with: String::new(),
            icon: String::new(),
        };
        assert!(matches!(
            save_quicklink(
                &store,
                None,
                input("Docs", "https://docs.rs/{argument name=\"Crate\"}")
            ),
            LibrarySave::Saved { .. }
        ));
        assert!(matches!(
            save_quicklink(&store, None, input("Empty", " ")),
            LibrarySave::Invalid { field: Some(field), .. } if field == "link"
        ));
        let document = quicklinks_document_of(&store, &[], Vec::new()).expect("readable");
        assert_eq!(document.quicklinks.len(), 1);
        assert_eq!(document.quicklinks[0].open_with, "");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
