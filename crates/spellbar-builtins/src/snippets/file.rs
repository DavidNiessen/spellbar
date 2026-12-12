//! The snippets file: a TOML document users may edit by hand, read into [`Snippet`]s and
//! edited in place so that comments and formatting survive.
//!
//! ```toml
//! [expansion]
//! enabled = true
//! trigger = "immediately"        # or "after-delimiter"
//! exclude-apps = ["org.keepassxc.KeePassXC"]
//!
//! [[snippets]]
//! id = "signature"
//! name = "Signature"
//! keyword = ";sig"
//! text = '''
//! Best regards,
//! {argument name="Sender" default="David"}'''
//! # expand = false               # keyword only finds it in search
//! # trigger = "after-delimiter"  # overrides [expansion] for this snippet
//! ```
//!
//! Reading never fails as a whole once the TOML parses: a snippet with a problem is left out
//! (or loses its keyword) and the problem is reported as a [`Problem`], so one typo does not
//! take every snippet away.

use std::collections::HashSet;
use std::fmt;

use spellbar_config::ConfigDocument;
use spellbar_config::list::{self, ListDocument, ListError, string, text_value};
use toml_edit::{Item, Table, Value};

/// The key of the list in the file.
const KEY: &str = "snippets";

/// The identifier of a snippet whose name has no letters or digits.
const FALLBACK_ID: &str = "snippet";

/// Header of a new snippets file.
const HEADER: &str = "\
# Spellbar snippets. Edit this file by hand or from Spellbar; changes apply right away.
#
# Each [[snippets]] entry needs a name and a text; a keyword expands it while typing.
# Placeholders such as {clipboard}, {date}, {cursor} and {argument name=\"...\"} are
# filled in when a snippet is inserted.
";

/// When a typed keyword expands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Trigger {
    /// As soon as the last character of the keyword is typed.
    #[default]
    Immediately,
    /// When a space, punctuation, Enter or Tab follows the keyword; the delimiter is kept.
    AfterDelimiter,
}

impl Trigger {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "immediately" => Some(Self::Immediately),
            "after-delimiter" => Some(Self::AfterDelimiter),
            _ => None,
        }
    }

    /// The value in the file.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Immediately => "immediately",
            Self::AfterDelimiter => "after-delimiter",
        }
    }
}

/// How typed keywords expand, from the `[expansion]` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpansionSettings {
    /// Whether keywords expand while typing at all.
    pub enabled: bool,
    /// When keywords expand, unless a snippet says otherwise.
    pub trigger: Trigger,
    /// Applications in which nothing expands, by identifier or name, ignoring case.
    pub exclude_apps: Vec<String>,
}

impl Default for ExpansionSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            trigger: Trigger::Immediately,
            exclude_apps: Vec::new(),
        }
    }
}

/// One snippet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snippet {
    /// Stable identifier, unique in the file.
    pub id: String,
    /// What it is called in search.
    pub name: String,
    /// What expands it while typing, and finds it in search.
    pub keyword: Option<String>,
    /// The text, with placeholders.
    pub text: String,
    /// Whether typing the keyword expands it.
    pub expand: bool,
    /// When the keyword expands, overriding [`ExpansionSettings::trigger`].
    pub trigger: Option<Trigger>,
}

/// What to store for a new or edited snippet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnippetFields {
    /// Name; must not be blank.
    pub name: String,
    /// Keyword; blank for none.
    pub keyword: String,
    /// Text; must not be empty.
    pub text: String,
}

/// Something wrong in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// Which entry, counted from 1 in the order of the file; `None` for the file as a whole.
    pub entry: Option<usize>,
    /// The entry's name, when it has one.
    pub name: Option<String>,
    /// The snippet the problem belongs to, when the entry could still be read (it lost a
    /// setting such as its keyword); `None` when the entry was left out.
    pub snippet_id: Option<String>,
    /// What is wrong.
    pub message: String,
}

impl Problem {
    pub(crate) fn file(message: impl Into<String>) -> Self {
        Self {
            entry: None,
            name: None,
            snippet_id: None,
            message: message.into(),
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.name, self.entry) {
            (Some(name), _) => write!(f, "“{name}”: {}", self.message),
            (None, Some(entry)) => write!(f, "snippet {entry}: {}", self.message),
            (None, None) => f.write_str(&self.message),
        }
    }
}

/// Why a change to the file was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// A field's value is not allowed; the field (`name`, `keyword`, `text`) and why.
    Field(&'static str, String),
    /// No snippet has this identifier.
    NotFound(String),
    /// The file's `snippets` key holds something other than `[[snippets]]` tables; editing
    /// would overwrite it, so it has to be fixed by hand first.
    NotAList,
}

impl From<ListError> for EditError {
    fn from(error: ListError) -> Self {
        match error {
            ListError::NotFound(id) => Self::NotFound(id),
            ListError::NotAList(_) => Self::NotAList,
        }
    }
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Field(_, message) => f.write_str(message),
            Self::NotFound(id) => write!(f, "No snippet {id}"),
            Self::NotAList => f.write_str(
                "`snippets` in the file is not a list of [[snippets]] tables; fix it by hand first",
            ),
        }
    }
}

/// The parsed file, ready to read and edit.
#[derive(Debug, Clone)]
pub struct SnippetFile {
    list: ListDocument,
    snippets: Vec<Snippet>,
    settings: ExpansionSettings,
    problems: Vec<Problem>,
}

impl Default for SnippetFile {
    fn default() -> Self {
        Self::from_list(ListDocument::new(KEY, FALLBACK_ID, HEADER))
    }
}

impl ConfigDocument for SnippetFile {
    type Entry = Snippet;

    fn parse(text: &str) -> Result<Self, String> {
        Self::parse(text)
    }

    fn to_text(&self) -> String {
        self.to_text()
    }

    fn entries(&self) -> &[Snippet] {
        &self.snippets
    }

    fn warnings(&self) -> Vec<String> {
        self.problems.iter().map(ToString::to_string).collect()
    }
}

impl SnippetFile {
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
            snippets: Vec::new(),
            settings: ExpansionSettings::default(),
            problems: Vec::new(),
        };
        file.read();
        file
    }

    /// The text to write back.
    pub fn to_text(&self) -> String {
        self.list.to_text()
    }

    /// The snippets that could be read, in the order of the file.
    pub fn snippets(&self) -> &[Snippet] {
        &self.snippets
    }

    /// The `[expansion]` settings.
    pub fn settings(&self) -> &ExpansionSettings {
        &self.settings
    }

    /// What is wrong in the file.
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    /// Adds a snippet at the end and returns it.
    ///
    /// # Errors
    ///
    /// Refuses a blank name, an empty text, or a keyword that is malformed or already taken.
    pub fn add(&mut self, fields: &SnippetFields) -> Result<Snippet, EditError> {
        let fields = self.check(fields, None)?;
        let mut table = Table::new();
        write_fields(&mut table, &fields);
        let id = self.list.push(&fields.name, table)?;
        self.read();
        self.get(&id).cloned().ok_or(EditError::NotFound(id))
    }

    /// Changes the name, keyword and text of snippet `id`, keeping its other settings and
    /// comments.
    ///
    /// # Errors
    ///
    /// Refuses what [`SnippetFile::add`] refuses, and an unknown `id`.
    pub fn update(&mut self, id: &str, fields: &SnippetFields) -> Result<Snippet, EditError> {
        let fields = self.check(fields, Some(id))?;
        write_fields(self.list.table_mut(id)?, &fields);
        self.read();
        self.get(id)
            .cloned()
            .ok_or_else(|| EditError::NotFound(id.to_owned()))
    }

    /// Deletes snippet `id`.
    ///
    /// # Errors
    ///
    /// Fails for an unknown `id`.
    pub fn remove(&mut self, id: &str) -> Result<Snippet, EditError> {
        let removed = self
            .get(id)
            .cloned()
            .ok_or_else(|| EditError::NotFound(id.to_owned()))?;
        self.list.remove(id)?;
        self.read();
        Ok(removed)
    }

    /// The snippet with this identifier.
    pub fn get(&self, id: &str) -> Option<&Snippet> {
        self.snippets.iter().find(|snippet| snippet.id == id)
    }

    /// Checks and normalises fields for snippet `editing` (`None` for a new one).
    fn check(
        &self,
        fields: &SnippetFields,
        editing: Option<&str>,
    ) -> Result<SnippetFields, EditError> {
        let name = fields.name.trim();
        if name.is_empty() {
            return Err(EditError::Field("name", "Give the snippet a name".into()));
        }
        if fields.text.is_empty() {
            return Err(EditError::Field("text", "The snippet has no text".into()));
        }
        let keyword = fields.keyword.trim();
        if !keyword.is_empty() {
            if let Some(message) = keyword_problem(keyword) {
                return Err(EditError::Field("keyword", message));
            }
            if let Some(other) = self.snippets.iter().find(|snippet| {
                Some(snippet.id.as_str()) != editing && snippet.keyword.as_deref() == Some(keyword)
            }) {
                return Err(EditError::Field(
                    "keyword",
                    format!("“{}” already uses this keyword", other.name),
                ));
            }
        }
        Ok(SnippetFields {
            name: name.to_owned(),
            keyword: keyword.to_owned(),
            text: fields.text.clone(),
        })
    }

    /// Reads settings and snippets from the document.
    fn read(&mut self) {
        self.problems.clear();
        self.settings = self.read_settings();
        self.snippets.clear();
        let Ok(entries) = self.list.entries() else {
            self.problems.push(Problem::file(
                "`snippets` must be a list of [[snippets]] tables",
            ));
            return;
        };
        let mut keywords = HashSet::new();
        for (index, (id, table)) in entries.into_iter().enumerate() {
            let entry = Some(index + 1);
            let name = string(table, "name")
                .map(str::trim)
                .filter(|name| !name.is_empty());
            let text = string(table, "text");
            let snippet_id = id.clone().filter(|_| name.is_some() && text.is_some());
            let mut problem = |message: String| {
                self.problems.push(Problem {
                    entry,
                    name: name.map(ToOwned::to_owned),
                    snippet_id: snippet_id.clone(),
                    message,
                });
            };
            let Some(id) = id else {
                problem("its `id` is used by an earlier snippet".into());
                continue;
            };
            let (Some(name), Some(text)) = (name, text) else {
                problem("needs a `name` and a `text`".into());
                continue;
            };
            let mut keyword = string(table, "keyword")
                .map(str::trim)
                .filter(|k| !k.is_empty())
                .map(ToOwned::to_owned);
            if let Some(word) = &keyword {
                if let Some(message) = keyword_problem(word) {
                    problem(format!("keyword ignored: {message}"));
                    keyword = None;
                } else if !keywords.insert(word.clone()) {
                    problem(format!("keyword `{word}` is used by an earlier snippet"));
                    keyword = None;
                }
            }
            let trigger = string(table, "trigger").and_then(|value| {
                let trigger = Trigger::parse(value);
                if trigger.is_none() {
                    problem(format!(
                        "`trigger` must be \"immediately\" or \"after-delimiter\", not \"{value}\""
                    ));
                }
                trigger
            });
            let expand = table.get("expand").and_then(Item::as_bool).unwrap_or(true);
            self.snippets.push(Snippet {
                id,
                name: name.trim().to_owned(),
                keyword,
                text: text.to_owned(),
                expand,
                trigger,
            });
        }
    }

    fn read_settings(&mut self) -> ExpansionSettings {
        let mut settings = ExpansionSettings::default();
        let Some(item) = self.list.document().get("expansion") else {
            return settings;
        };
        let Some(table) = item.as_table_like() else {
            self.problems
                .push(Problem::file("`expansion` must be a table"));
            return settings;
        };
        if let Some(enabled) = table.get("enabled").and_then(Item::as_bool) {
            settings.enabled = enabled;
        }
        if let Some(value) = table.get("trigger").and_then(Item::as_str) {
            match Trigger::parse(value) {
                Some(trigger) => settings.trigger = trigger,
                None => self.problems.push(Problem::file(format!(
                    "expansion `trigger` must be \"immediately\" or \"after-delimiter\", not \"{value}\""
                ))),
            }
        }
        if let Some(apps) = table.get("exclude-apps").and_then(Item::as_array) {
            settings.exclude_apps = apps
                .iter()
                .filter_map(Value::as_str)
                .map(ToOwned::to_owned)
                .collect();
        }
        settings
    }
}

fn write_fields(table: &mut Table, fields: &SnippetFields) {
    list::set(table, "name", fields.name.as_str());
    list::set_or_remove(table, "keyword", &fields.keyword);
    list::set(table, "text", text_value(&fields.text));
}

/// Why `keyword` cannot be a keyword.
fn keyword_problem(keyword: &str) -> Option<String> {
    if keyword.chars().any(char::is_whitespace) {
        return Some("A keyword cannot contain spaces".into());
    }
    if keyword.chars().any(char::is_control) {
        return Some("A keyword cannot contain control characters".into());
    }
    if keyword.chars().count() > 64 {
        return Some("A keyword can be at most 64 characters long".into());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(name: &str, keyword: &str, text: &str) -> SnippetFields {
        SnippetFields {
            name: name.into(),
            keyword: keyword.into(),
            text: text.into(),
        }
    }

    const HAND_WRITTEN: &str = r#"# my snippets
[expansion]
trigger = "after-delimiter"
exclude-apps = ["Terminal"]

[[snippets]]
name = "Signature"   # used in mail
keyword = ";sig"
text = "Best regards"

[[snippets]]
id = "addr"
name = "Address"
keyword = ";sig"
text = "Main Street 1"
trigger = "immediately"

[[snippets]]
name = "Broken"

[[snippets]]
name = "Quiet"
keyword = "a b"
text = "x"
expand = false
"#;

    #[test]
    fn hand_written_files_are_read_with_their_problems() {
        let file = SnippetFile::parse(HAND_WRITTEN).expect("valid TOML");
        assert_eq!(
            file.settings(),
            &ExpansionSettings {
                enabled: true,
                trigger: Trigger::AfterDelimiter,
                exclude_apps: vec!["Terminal".into()],
            }
        );
        let ids: Vec<_> = file.snippets().iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["signature", "addr", "quiet"]);
        assert_eq!(file.snippets()[0].keyword.as_deref(), Some(";sig"));
        // The second use of a keyword is dropped, with a problem.
        assert_eq!(file.snippets()[1].keyword, None);
        assert_eq!(file.snippets()[1].trigger, Some(Trigger::Immediately));
        assert!(!file.snippets()[2].expand);
        assert_eq!(file.snippets()[2].keyword, None);
        let entries: Vec<_> = file.problems().iter().map(|p| p.entry).collect();
        assert_eq!(entries, [Some(2), Some(3), Some(4)]);
        // Problems name their snippet and point at it when it was still read.
        let owners: Vec<_> = file
            .problems()
            .iter()
            .map(|p| p.snippet_id.as_deref())
            .collect();
        assert_eq!(owners, [Some("addr"), None, Some("quiet")]);
        assert!(
            file.problems()[1]
                .to_string()
                .starts_with("“Broken”: needs a `name` and a `text`")
        );
    }

    #[test]
    fn invalid_toml_is_an_error() {
        assert!(SnippetFile::parse("[[snippets]\nname = ").is_err());
    }

    #[test]
    fn edits_keep_comments_and_other_settings() {
        let mut file = SnippetFile::parse(HAND_WRITTEN).expect("valid TOML");
        let updated = file
            .update("signature", &fields("Signature", ";sg", "Kind regards"))
            .expect("updated");
        assert_eq!(updated.keyword.as_deref(), Some(";sg"));
        let text = file.to_text();
        assert!(text.starts_with("# my snippets\n"));
        assert!(text.contains("exclude-apps = [\"Terminal\"]"));
        assert!(text.contains("id = \"signature\""));
        assert!(text.contains("expand = false"));

        // A renamed snippet keeps its id.
        file.update(
            "signature",
            &fields("Mail Signature", ";sg", "Kind regards"),
        )
        .expect("renamed");
        let reread = SnippetFile::parse(&file.to_text()).expect("valid TOML");
        assert_eq!(
            reread.get("signature").map(|s| s.name.as_str()),
            Some("Mail Signature")
        );
    }

    #[test]
    fn new_files_keep_the_header_on_top() {
        let mut file = SnippetFile::default();
        file.add(&fields("A", "", "a")).expect("added");
        file.add(&fields("B", "", "b")).expect("added");
        let text = file.to_text();
        assert!(text.starts_with(HEADER), "{text}");
        assert!(text.contains("text = \"a\"\n\n[[snippets]]"), "{text}");
    }

    #[test]
    fn a_malformed_list_is_not_overwritten() {
        let mut file = SnippetFile::parse("snippets = \"oops\"\n").expect("valid TOML");
        assert_eq!(file.problems().len(), 1);
        assert_eq!(file.add(&fields("A", "", "a")), Err(EditError::NotAList));
        assert_eq!(file.to_text(), "snippets = \"oops\"\n");
    }

    #[test]
    fn adding_and_removing() {
        let mut file = SnippetFile::default();
        let first = file
            .add(&fields(" Greeting ", "", "Hello\nWorld"))
            .expect("added");
        assert_eq!(first.id, "greeting");
        assert_eq!(first.name, "Greeting");
        let second = file.add(&fields("Greeting", ";hi", "Hi")).expect("added");
        assert_eq!(second.id, "greeting-2");
        assert_eq!(
            file.add(&fields("Other", ";hi", "x")),
            Err(EditError::Field(
                "keyword",
                "“Greeting” already uses this keyword".into()
            ))
        );
        assert!(matches!(
            file.add(&fields(" ", "", "x")),
            Err(EditError::Field("name", _))
        ));
        assert!(matches!(
            file.add(&fields("x", "", "")),
            Err(EditError::Field("text", _))
        ));
        assert!(matches!(
            file.add(&fields("x", "a b", "x")),
            Err(EditError::Field("keyword", _))
        ));

        let text = file.to_text();
        assert!(text.starts_with("# Spellbar snippets."));
        assert!(text.contains("text = '''\nHello\nWorld'''"), "{text}");
        let reread = SnippetFile::parse(&text).expect("valid TOML");
        assert_eq!(reread.snippets(), file.snippets());

        file.remove("greeting").expect("removed");
        assert_eq!(file.snippets().len(), 1);
        assert_eq!(
            file.remove("greeting"),
            Err(EditError::NotFound("greeting".into()))
        );
    }

    #[test]
    fn texts_round_trip_exactly() {
        for text in [
            "plain",
            "two\nlines",
            "ends with quote'\nx'",
            "has ''' inside\n",
            "tab\tand \"quotes\"\n",
            "windows\r\nline ends",
            "\nleading newline",
            "trailing newline\n",
            "backslash \\ and {date}\n",
        ] {
            let mut file = SnippetFile::default();
            file.add(&fields("T", "", text)).expect("added");
            let reread = SnippetFile::parse(&file.to_text()).expect("valid TOML");
            assert_eq!(reread.snippets()[0].text, text, "{text:?}");
        }
    }
}
