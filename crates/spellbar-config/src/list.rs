//! Lists of entries in a TOML file, such as `[[snippets]]` or `[[quicklinks]]`, edited in
//! place so that the user's comments and formatting survive.
//!
//! Every entry has an identifier: its `id` key, or a [`slug`] of its `name` when the user
//! left `id` out. An entry whose identifier an earlier entry already has gets none, so the
//! file's reader can report it instead of mixing the two up.

use std::collections::HashSet;
use std::fmt;

use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, Value};

/// Why a list could not be edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListError {
    /// No entry has this identifier.
    NotFound(String),
    /// The list's key holds something other than an array of tables; editing would
    /// overwrite it, so it has to be fixed by hand first. Holds the key.
    NotAList(&'static str),
}

impl fmt::Display for ListError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(id) => write!(f, "Nothing has the identifier “{id}”"),
            Self::NotAList(key) => write!(
                f,
                "`{key}` in the file is not a list of [[{key}]] tables; fix it by hand first"
            ),
        }
    }
}

impl std::error::Error for ListError {}

/// A TOML document with a list of entries under one key.
#[derive(Debug, Clone)]
pub struct ListDocument {
    document: DocumentMut,
    key: &'static str,
    /// The identifier of entries without a usable name.
    fallback_id: &'static str,
}

impl ListDocument {
    /// A new document that holds only `header`, a comment for people who open the file.
    ///
    /// # Panics
    ///
    /// Panics when `header` is not valid TOML; it is a constant of the caller.
    pub fn new(key: &'static str, fallback_id: &'static str, header: &str) -> Self {
        Self {
            document: header.parse().expect("the header is valid TOML"),
            key,
            fallback_id,
        }
    }

    /// Parses a file's text.
    ///
    /// # Errors
    ///
    /// Fails when the text is not valid TOML; the message says where.
    pub fn parse(key: &'static str, fallback_id: &'static str, text: &str) -> Result<Self, String> {
        let document = text
            .parse()
            .map_err(|error: toml_edit::TomlError| error.to_string())?;
        Ok(Self {
            document,
            key,
            fallback_id,
        })
    }

    /// The text to write back.
    pub fn to_text(&self) -> String {
        self.document.to_string()
    }

    /// The whole document, for settings outside the list.
    pub fn document(&self) -> &DocumentMut {
        &self.document
    }

    /// The whole document, for settings outside the list.
    pub fn document_mut(&mut self) -> &mut DocumentMut {
        &mut self.document
    }

    /// The key of the list.
    pub fn key(&self) -> &'static str {
        self.key
    }

    /// Turns to another list of the same document, under `key`, whose entries without a
    /// usable name get `fallback_id`: for files that keep several lists, such as
    /// `[[commands]]` and `[[layouts]]`. The other lists stay as they are.
    pub fn select(&mut self, key: &'static str, fallback_id: &'static str) -> &mut Self {
        self.key = key;
        self.fallback_id = fallback_id;
        self
    }

    /// The entries with their identifiers, in the order of the file. Empty when the file has
    /// no list yet.
    ///
    /// # Errors
    ///
    /// Fails when the key holds something other than an array of tables.
    pub fn entries(&self) -> Result<Vec<(Option<String>, &Table)>, ListError> {
        let Some(item) = self.document.get(self.key) else {
            return Ok(Vec::new());
        };
        let entries = item
            .as_array_of_tables()
            .ok_or(ListError::NotAList(self.key))?;
        Ok(self.derived_ids(entries).into_iter().zip(entries).collect())
    }

    /// Appends `table`, giving it an `id` derived from `name` that no entry has yet, and
    /// returns that identifier. The first entry takes over the comments at the end of an
    /// otherwise empty document (such as a header) so they stay above it; later ones are
    /// separated by a blank line.
    ///
    /// # Errors
    ///
    /// Fails when the key holds something other than an array of tables.
    pub fn push(&mut self, name: &str, mut table: Table) -> Result<String, ListError> {
        let id = self.unique_id(name)?;
        // The identifier goes first, where people look for it.
        let mut entry = Table::new();
        entry.insert("id", toml_edit::value(id.as_str()));
        for (key, value) in table.iter_mut() {
            entry.insert(&key, std::mem::take(value));
        }
        let first = self.list_mut()?.is_empty();
        if first {
            let only_entry = self.document.iter().count() == 1;
            let trailing = self.document.trailing().as_str().unwrap_or("").to_owned();
            if only_entry && !trailing.trim().is_empty() {
                entry
                    .decor_mut()
                    .set_prefix(format!("{}\n", trailing.trim_end()) + "\n");
                self.document.set_trailing("");
            }
        } else {
            entry.decor_mut().set_prefix("\n");
        }
        self.list_mut()?.push(entry);
        Ok(id)
    }

    /// The entry `id`, to change in place. Entries written by hand may lack an `id`; the
    /// derived one is written in, so it stays stable when the name changes.
    ///
    /// # Errors
    ///
    /// Fails for an unknown `id`, or when the key does not hold a list.
    pub fn table_mut(&mut self, id: &str) -> Result<&mut Table, ListError> {
        let index = self.index_of(id)?;
        let table = self
            .list_mut()?
            .get_mut(index)
            .ok_or_else(|| ListError::NotFound(id.to_owned()))?;
        if table.get("id").is_none() {
            table.insert("id", toml_edit::value(id));
        }
        Ok(table)
    }

    /// Deletes entry `id`.
    ///
    /// # Errors
    ///
    /// Fails for an unknown `id`, or when the key does not hold a list.
    pub fn remove(&mut self, id: &str) -> Result<(), ListError> {
        let index = self.index_of(id)?;
        self.list_mut()?.remove(index);
        Ok(())
    }

    /// An identifier for an entry called `name` that no entry has yet.
    fn unique_id(&self, name: &str) -> Result<String, ListError> {
        let entries = self.entries()?;
        let taken: HashSet<&str> = entries.iter().filter_map(|(id, _)| id.as_deref()).collect();
        let base = slug(name, self.fallback_id);
        if !taken.contains(base.as_str()) {
            return Ok(base);
        }
        let mut n = 2_usize;
        loop {
            let id = format!("{base}-{n}");
            if !taken.contains(id.as_str()) {
                return Ok(id);
            }
            n += 1;
        }
    }

    fn index_of(&self, id: &str) -> Result<usize, ListError> {
        self.entries()?
            .iter()
            .position(|(entry, _)| entry.as_deref() == Some(id))
            .ok_or_else(|| ListError::NotFound(id.to_owned()))
    }

    fn list_mut(&mut self) -> Result<&mut ArrayOfTables, ListError> {
        if !self.document.contains_key(self.key) {
            self.document
                .insert(self.key, Item::ArrayOfTables(ArrayOfTables::new()));
        }
        self.document
            .get_mut(self.key)
            .and_then(Item::as_array_of_tables_mut)
            .ok_or(ListError::NotAList(self.key))
    }

    fn derived_ids(&self, entries: &ArrayOfTables) -> Vec<Option<String>> {
        let mut seen = HashSet::new();
        let mut ids = Vec::with_capacity(entries.len());
        for table in entries {
            let id = match string(table, "id")
                .map(str::trim)
                .filter(|id| !id.is_empty())
            {
                Some(id) => Some(id.to_owned()),
                None => string(table, "name").map(|name| slug(name, self.fallback_id)),
            };
            ids.push(id.filter(|id| seen.insert(id.clone())));
        }
        ids
    }
}

/// The string at `key` in `table`.
pub fn string<'a>(table: &'a Table, key: &str) -> Option<&'a str> {
    table.get(key).and_then(Item::as_str)
}

/// Sets `key` to `value`, keeping a comment after the old value.
pub fn set(table: &mut Table, key: &str, value: impl Into<Value>) {
    let mut value = value.into();
    if let Some(old) = table.get(key).and_then(Item::as_value) {
        *value.decor_mut() = old.decor().clone();
    }
    table.insert(key, Item::Value(value));
}

/// Sets `key` to `value` like [`set`], or removes it when `value` is empty.
pub fn set_or_remove(table: &mut Table, key: &str, value: &str) {
    if value.is_empty() {
        table.remove(key);
    } else {
        set(table, key, value);
    }
}

/// A lower-case identifier from a name: letters and digits joined by dashes, or `fallback`
/// when the name has neither.
pub fn slug(name: &str, fallback: &str) -> String {
    let mut slug = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        fallback.into()
    } else {
        slug
    }
}

/// `text` as a TOML value: a multi-line literal string where that can hold it exactly, so
/// the file stays readable, else a basic string.
pub fn text_value(text: &str) -> Value {
    let literal_ok = text.contains('\n')
        && !text.contains("'''")
        && !text.ends_with('\'')
        && text
            .chars()
            .all(|c| c == '\n' || c == '\t' || !c.is_control());
    if literal_ok {
        // A newline right after the opening quotes is not part of the string.
        if let Ok(value) = format!("'''\n{text}'''").parse::<Value>()
            && value.as_str() == Some(text)
        {
            return value;
        }
    }
    Value::from(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "# Things. Edit by hand.\n";

    fn table(name: &str) -> Table {
        let mut table = Table::new();
        table.insert("name", toml_edit::value(name));
        table
    }

    #[test]
    fn new_files_keep_the_header_on_top() {
        let mut list = ListDocument::new("things", "thing", HEADER);
        assert_eq!(list.push("A", table("A")).expect("pushed"), "a");
        assert_eq!(list.push("A", table("A")).expect("pushed"), "a-2");
        assert_eq!(
            list.to_text(),
            "# Things. Edit by hand.\n\n[[things]]\nid = \"a\"\nname = \"A\"\n\n\
             [[things]]\nid = \"a-2\"\nname = \"A\"\n"
        );
    }

    #[test]
    fn identifiers_are_derived_and_pinned_on_edit() {
        let text = "[[things]]\nname = \"Hello World\" # hi\n\n[[things]]\nid = \"hello-world\"\n\
                    name = \"Twin\"\n\n[[things]]\nname = \"!!\"\n";
        let mut list = ListDocument::parse("things", "thing", text).expect("parses");
        let ids: Vec<_> = list
            .entries()
            .expect("a list")
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert_eq!(
            ids,
            [Some("hello-world".into()), None, Some("thing".into())]
        );
        set(
            list.table_mut("hello-world").expect("found"),
            "name",
            "Renamed",
        );
        assert!(
            list.to_text()
                .starts_with("[[things]]\nname = \"Renamed\" # hi\nid = \"hello-world\"\n"),
            "{}",
            list.to_text()
        );
        list.remove("thing").expect("removed");
        assert_eq!(list.entries().expect("a list").len(), 2);
        assert_eq!(list.remove("nope"), Err(ListError::NotFound("nope".into())));
    }

    #[test]
    fn a_malformed_list_is_not_overwritten() {
        let mut list = ListDocument::parse("things", "thing", "things = 3\n").expect("parses");
        assert_eq!(list.entries().err(), Some(ListError::NotAList("things")));
        assert_eq!(
            list.push("A", table("A")),
            Err(ListError::NotAList("things"))
        );
        assert_eq!(list.to_text(), "things = 3\n");
    }

    #[test]
    fn texts_round_trip_exactly() {
        for text in [
            "plain",
            "two\nlines",
            "ends with quote'\nx'",
            "has ''' inside\n",
            "\nstarts with a newline",
            "tab\tand\r\nCRLF",
        ] {
            let value = text_value(text);
            assert_eq!(value.as_str(), Some(text), "{text:?}");
            let reparsed: Value = value.to_string().parse().expect("valid TOML");
            assert_eq!(reparsed.as_str(), Some(text), "{text:?}");
        }
    }

    #[test]
    fn slugs() {
        assert_eq!(slug("Hello, World!", "x"), "hello-world");
        assert_eq!(slug("Grüße 2026", "x"), "grüße-2026");
        assert_eq!(slug("  --  ", "x"), "x");
    }

    #[test]
    fn several_lists_share_one_document() {
        let mut list = ListDocument::new("commands", "command", HEADER);
        list.push("Left", table("Left")).expect("pushed");
        list.select("layouts", "layout")
            .push("Left", table("Left"))
            .expect("pushed");
        assert_eq!(list.key(), "layouts");
        assert_eq!(list.entries().expect("a list").len(), 1);
        list.remove("left").expect("removed");
        assert!(list.entries().expect("a list").is_empty());
        let commands = list
            .select("commands", "command")
            .entries()
            .expect("a list");
        assert_eq!(commands.len(), 1, "the other list is untouched");
    }
}
