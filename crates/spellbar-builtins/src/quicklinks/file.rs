//! The quicklinks file: a TOML document users may edit by hand, read into [`Quicklink`]s and
//! edited in place so that comments and formatting survive.
//!
//! ```toml
//! [[quicklinks]]
//! id = "search-crates"
//! name = "Search Crates"
//! link = "https://crates.io/search?q={argument name=\"Crate\"}"
//! # open-with = "org.mozilla.firefox.desktop"   # an application ID; the default app otherwise
//! # icon = "📦"                                   # an emoji
//! ```
//!
//! Reading never fails as a whole once the TOML parses: an entry with a problem is left out
//! and the problem is reported, so one typo does not take every quicklink away.

use std::fmt;

use spellbar_config::ConfigDocument;
use spellbar_config::list::{self, ListDocument, ListError, string};
use spellbar_placeholders::{Severity, Template};
use toml_edit::Table;

/// The key of the list in the file.
const KEY: &str = "quicklinks";

/// The identifier of a quicklink whose name has no letters or digits.
const FALLBACK_ID: &str = "quicklink";

/// Header of a new quicklinks file.
const HEADER: &str = "\
# Spellbar quicklinks. Edit this file by hand or from Spellbar; changes apply right away.
#
# Each [[quicklinks]] entry needs a name and a link: a URL (https://, mailto:, an app's own
# scheme) or a file or folder path (~ is your home folder). Placeholders such as
# {argument name=\"Query\"}, {clipboard} and {selection} are filled in when it opens; in URLs
# their values are percent-encoded. `open-with` names an application ID to open it with.
";

/// One quicklink.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quicklink {
    /// Stable identifier, unique in the file.
    pub id: String,
    /// What it is called in search.
    pub name: String,
    /// The URL or path, with placeholders.
    pub link: String,
    /// The application to open it with, by app ID; the default application when `None`.
    pub open_with: Option<String>,
    /// An emoji to show instead of the icon derived from the link.
    pub icon: Option<String>,
}

/// What to store for a new or edited quicklink.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QuicklinkFields {
    /// Name; must not be blank.
    pub name: String,
    /// Link; must not be blank, and its placeholders must be valid.
    pub link: String,
    /// Application ID; blank for the default application.
    pub open_with: String,
    /// Emoji; blank for the icon derived from the link.
    pub icon: String,
}

impl From<&Quicklink> for QuicklinkFields {
    fn from(quicklink: &Quicklink) -> Self {
        Self {
            name: quicklink.name.clone(),
            link: quicklink.link.clone(),
            open_with: quicklink.open_with.clone().unwrap_or_default(),
            icon: quicklink.icon.clone().unwrap_or_default(),
        }
    }
}

/// Something wrong in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// Which entry, counted from 1 in the order of the file; `None` for the file as a whole.
    pub entry: Option<usize>,
    /// The entry's name, when it has one.
    pub name: Option<String>,
    /// What is wrong.
    pub message: String,
}

impl Problem {
    pub(crate) fn file(message: impl Into<String>) -> Self {
        Self {
            entry: None,
            name: None,
            message: message.into(),
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.name, self.entry) {
            (Some(name), _) => write!(f, "“{name}”: {}", self.message),
            (None, Some(entry)) => write!(f, "quicklink {entry}: {}", self.message),
            (None, None) => f.write_str(&self.message),
        }
    }
}

/// Why a change to the file was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// A field's value is not allowed; the field (`name`, `link`, `icon`) and why.
    Field(&'static str, String),
    /// The file's list cannot be edited.
    List(ListError),
}

impl From<ListError> for EditError {
    fn from(error: ListError) -> Self {
        Self::List(error)
    }
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Field(_, message) => f.write_str(message),
            Self::List(error) => error.fmt(f),
        }
    }
}

/// The parsed file, ready to read and edit.
#[derive(Debug, Clone)]
pub struct QuicklinkFile {
    list: ListDocument,
    quicklinks: Vec<Quicklink>,
    problems: Vec<Problem>,
}

impl Default for QuicklinkFile {
    fn default() -> Self {
        Self::from_list(ListDocument::new(KEY, FALLBACK_ID, HEADER))
    }
}

impl ConfigDocument for QuicklinkFile {
    type Entry = Quicklink;

    fn parse(text: &str) -> Result<Self, String> {
        Self::parse(text)
    }

    fn to_text(&self) -> String {
        self.to_text()
    }

    fn entries(&self) -> &[Quicklink] {
        &self.quicklinks
    }

    fn warnings(&self) -> Vec<String> {
        self.problems.iter().map(ToString::to_string).collect()
    }
}

impl QuicklinkFile {
    /// Parses the file's text.
    ///
    /// # Errors
    ///
    /// Fails when the text is not valid TOML; the message says where.
    pub fn parse(text: &str) -> Result<Self, String> {
        ListDocument::parse(KEY, FALLBACK_ID, text).map(Self::from_list)
    }

    fn from_list(list: ListDocument) -> Self {
        let mut file = Self {
            list,
            quicklinks: Vec::new(),
            problems: Vec::new(),
        };
        file.read();
        file
    }

    /// The text to write back.
    pub fn to_text(&self) -> String {
        self.list.to_text()
    }

    /// The quicklinks that could be read, in the order of the file.
    pub fn quicklinks(&self) -> &[Quicklink] {
        &self.quicklinks
    }

    /// What is wrong in the file.
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    /// The quicklink with this identifier.
    pub fn get(&self, id: &str) -> Option<&Quicklink> {
        self.quicklinks.iter().find(|quicklink| quicklink.id == id)
    }

    /// Adds a quicklink at the end and returns it.
    ///
    /// # Errors
    ///
    /// Refuses a blank name or link, a link with broken placeholders, or an icon that is not
    /// a short text.
    pub fn add(&mut self, fields: &QuicklinkFields) -> Result<Quicklink, EditError> {
        let fields = check(fields)?;
        let mut table = Table::new();
        write_fields(&mut table, &fields);
        let id = self.list.push(&fields.name, table)?;
        self.read();
        self.get(&id)
            .cloned()
            .ok_or(EditError::List(ListError::NotFound(id)))
    }

    /// Changes quicklink `id`, keeping comments and settings the form does not show.
    ///
    /// # Errors
    ///
    /// Refuses what [`QuicklinkFile::add`] refuses, and an unknown `id`.
    pub fn update(&mut self, id: &str, fields: &QuicklinkFields) -> Result<Quicklink, EditError> {
        let fields = check(fields)?;
        write_fields(self.list.table_mut(id)?, &fields);
        self.read();
        self.get(id)
            .cloned()
            .ok_or_else(|| EditError::List(ListError::NotFound(id.to_owned())))
    }

    /// Deletes quicklink `id`.
    ///
    /// # Errors
    ///
    /// Fails for an unknown `id`.
    pub fn remove(&mut self, id: &str) -> Result<Quicklink, EditError> {
        let removed = self
            .get(id)
            .cloned()
            .ok_or_else(|| EditError::List(ListError::NotFound(id.to_owned())))?;
        self.list.remove(id)?;
        self.read();
        Ok(removed)
    }

    fn read(&mut self) {
        self.problems.clear();
        self.quicklinks.clear();
        let Ok(entries) = self.list.entries() else {
            self.problems.push(Problem::file(
                "`quicklinks` must be a list of [[quicklinks]] tables",
            ));
            return;
        };
        for (index, (id, table)) in entries.into_iter().enumerate() {
            let name = string(table, "name")
                .map(str::trim)
                .filter(|name| !name.is_empty());
            let mut problem = |message: &str| {
                self.problems.push(Problem {
                    entry: Some(index + 1),
                    name: name.map(ToOwned::to_owned),
                    message: message.to_owned(),
                });
            };
            let Some(id) = id else {
                problem("its `id` is used by an earlier quicklink");
                continue;
            };
            let link = string(table, "link")
                .map(str::trim)
                .filter(|link| !link.is_empty());
            let (Some(name), Some(link)) = (name, link) else {
                problem("needs a `name` and a `link`");
                continue;
            };
            let optional = |key: &str| {
                string(table, key)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(ToOwned::to_owned)
            };
            let mut icon = optional("icon");
            if let Some(message) = icon.as_deref().and_then(icon_problem) {
                problem(&format!("icon ignored: {message}"));
                icon = None;
            }
            self.quicklinks.push(Quicklink {
                id,
                name: name.to_owned(),
                link: link.to_owned(),
                open_with: optional("open-with"),
                icon,
            });
        }
    }
}

/// Checks and normalises fields.
fn check(fields: &QuicklinkFields) -> Result<QuicklinkFields, EditError> {
    let name = fields.name.trim();
    if name.is_empty() {
        return Err(EditError::Field("name", "Give the quicklink a name".into()));
    }
    let link = fields.link.trim();
    if link.is_empty() {
        return Err(EditError::Field(
            "link",
            "Enter a URL or a file or folder path".into(),
        ));
    }
    if link.contains(['\n', '\r']) {
        return Err(EditError::Field(
            "link",
            "A link must fit on one line".into(),
        ));
    }
    let errors: Vec<String> = Template::parse(link)
        .diagnostics()
        .iter()
        .filter(|diagnostic| diagnostic.severity == Severity::Error)
        .map(|diagnostic| diagnostic.message.clone())
        .collect();
    if !errors.is_empty() {
        return Err(EditError::Field("link", errors.join("; ")));
    }
    let icon = fields.icon.trim();
    if let Some(message) = icon_problem(icon).filter(|_| !icon.is_empty()) {
        return Err(EditError::Field("icon", message));
    }
    Ok(QuicklinkFields {
        name: name.to_owned(),
        link: link.to_owned(),
        open_with: fields.open_with.trim().to_owned(),
        icon: icon.to_owned(),
    })
}

/// Why `icon` cannot be a quicklink's icon: icons are emoji or other short texts.
fn icon_problem(icon: &str) -> Option<String> {
    (icon.chars().count() > 8 || icon.chars().any(char::is_whitespace))
        .then(|| "Use an emoji as the icon".into())
}

fn write_fields(table: &mut Table, fields: &QuicklinkFields) {
    list::set(table, "name", fields.name.as_str());
    list::set(table, "link", fields.link.as_str());
    list::set_or_remove(table, "open-with", &fields.open_with);
    list::set_or_remove(table, "icon", &fields.icon);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(name: &str, link: &str) -> QuicklinkFields {
        QuicklinkFields {
            name: name.into(),
            link: link.into(),
            ..QuicklinkFields::default()
        }
    }

    const HAND_WRITTEN: &str = r#"# mine
[[quicklinks]]
name = "Docs"   # rust docs
link = "https://docs.rs/{argument name=Crate}"
open-with = "firefox.desktop"

[[quicklinks]]
name = "Broken"

[[quicklinks]]
name = "Home"
link = "~/"
icon = "not an emoji at all"

[[quicklinks]]
id = "docs"
name = "Twin"
link = "x"
"#;

    #[test]
    fn hand_written_files_are_read_with_their_problems() {
        let file = QuicklinkFile::parse(HAND_WRITTEN).expect("valid TOML");
        let ids: Vec<_> = file.quicklinks().iter().map(|q| q.id.as_str()).collect();
        assert_eq!(ids, ["docs", "home"]);
        assert_eq!(
            file.quicklinks()[0].open_with.as_deref(),
            Some("firefox.desktop")
        );
        assert_eq!(file.quicklinks()[1].icon, None);
        let problems: Vec<_> = file.problems().iter().map(ToString::to_string).collect();
        assert_eq!(
            problems,
            [
                "“Broken”: needs a `name` and a `link`",
                "“Home”: icon ignored: Use an emoji as the icon",
                "“Twin”: its `id` is used by an earlier quicklink",
            ]
        );
    }

    #[test]
    fn edits_keep_comments_and_ids() {
        let mut file = QuicklinkFile::parse(HAND_WRITTEN).expect("valid TOML");
        let changed = file
            .update(
                "docs",
                &QuicklinkFields {
                    name: "Rust Docs".into(),
                    link: "https://docs.rs/{argument}".into(),
                    open_with: String::new(),
                    icon: "📦".into(),
                },
            )
            .expect("updated");
        assert_eq!(changed.open_with, None);
        let text = file.to_text();
        assert!(
            text.contains("name = \"Rust Docs\"   # rust docs"),
            "{text}"
        );
        assert!(!text.contains("open-with"), "{text}");
        let reread = QuicklinkFile::parse(&text).expect("valid TOML");
        assert_eq!(
            reread.get("docs").map(|q| q.name.as_str()),
            Some("Rust Docs")
        );
        assert_eq!(
            reread.get("docs").and_then(|q| q.icon.as_deref()),
            Some("📦")
        );
    }

    #[test]
    fn adding_checks_fields() {
        let mut file = QuicklinkFile::default();
        let added = file
            .add(&fields(" Search ", " https://example.com/?q={argument} "))
            .expect("added");
        assert_eq!(
            (added.id.as_str(), added.name.as_str(), added.link.as_str()),
            ("search", "Search", "https://example.com/?q={argument}")
        );
        assert!(file.to_text().starts_with("# Spellbar quicklinks."));
        for (bad, field) in [
            (fields(" ", "x"), "name"),
            (fields("x", " "), "link"),
            (fields("x", "a\nb"), "link"),
            (fields("x", "https://e.com/{date format=%Y}"), "link"),
            (
                QuicklinkFields {
                    icon: "two words".into(),
                    ..fields("x", "y")
                },
                "icon",
            ),
        ] {
            assert!(
                matches!(file.add(&bad), Err(EditError::Field(f, _)) if f == field),
                "{bad:?}"
            );
        }
        file.remove("search").expect("removed");
        assert!(file.quicklinks().is_empty());
        assert!(file.remove("search").is_err());
    }
}
