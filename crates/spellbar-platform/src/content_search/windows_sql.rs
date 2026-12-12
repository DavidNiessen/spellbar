//! The Windows Search SQL for a [`ContentQuery`], run against the `SystemIndex` catalog.
//!
//! `CONTAINS(*, …)` searches the full-text properties (the contents and the names): each word
//! as a prefix (`"word*"`), each phrase as written, all of them (`AND`). `SCOPE` keeps results
//! below the given folders. String literals double their single quotes; terms are cleaned of
//! double quotes and wildcards before they get here.

use std::path::{Path, PathBuf};

use super::ContentQuery;

/// The columns asked for, in this order.
pub(crate) const COLUMNS: [&str; 2] = ["System.ItemPathDisplay", "System.DateModified"];

/// The SQL, or `None` when there is nothing to look for.
pub(crate) fn sql(query: &ContentQuery, folders: &[PathBuf]) -> Option<String> {
    let conditions: Vec<String> = query
        .terms()
        .map(|term| {
            if term.phrase {
                format!("\"{}\"", term.text)
            } else {
                format!("\"{}*\"", term.text)
            }
        })
        .collect();
    if conditions.is_empty() {
        return None;
    }
    let mut clauses = vec![format!(
        "CONTAINS(*, {})",
        literal(&conditions.join(" AND "))
    )];
    let scopes: Vec<String> = folders
        .iter()
        .map(|folder| format!("SCOPE={}", literal(&scope_url(folder))))
        .collect();
    if !scopes.is_empty() {
        clauses.push(format!("({})", scopes.join(" OR ")));
    }
    let extensions = query.clean_extensions();
    if !extensions.is_empty() {
        let names: Vec<String> = extensions
            .iter()
            .map(|ext| format!("System.FileExtension = {}", literal(&format!(".{ext}"))))
            .collect();
        clauses.push(format!("({})", names.join(" OR ")));
    }
    clauses.push("System.ItemType <> 'Directory'".to_owned());
    Some(format!(
        "SELECT TOP {limit} {columns} FROM SystemIndex WHERE {clauses} \
         ORDER BY System.Search.Rank DESC",
        limit = query.clamped_limit(),
        columns = COLUMNS.join(", "),
        clauses = clauses.join(" AND "),
    ))
}

/// A SQL string literal.
fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// `file:` and the folder with forward slashes, as `SCOPE` takes it.
fn scope_url(folder: &Path) -> String {
    format!("file:{}", folder.to_string_lossy().replace('\\', "/"))
}
