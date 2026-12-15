//! Scoped search (BAR-17): a keyword at the start of the query, followed by a space or Tab,
//! narrows root search to one source, such as `f invoice` for files or `c` for clipboard
//! history.
//!
//! Providers declare their scope ([`Provider::scope`](crate::Provider::scope)); the engine
//! adds the scopes that span providers ([`builtin_scopes`]). The user can replace a scope's
//! keywords or turn it off ([`Customizations::scopes`](crate::Customizations::scopes)).
//!
//! A scope either searches a subset of root search ([`ScopeTarget::Search`]) or hands the rest
//! of the query to a command's view ([`ScopeTarget::Command`]), for sources whose items live
//! in a view rather than in root search, such as clipboard history or the emoji picker.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use spellbar_protocol::Icon;

use crate::item::ItemId;
use crate::provider::SectionKind;
use crate::text::fold;

/// What a scope searches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScopeTarget {
    /// Root search over the items of these providers and sections only, without answers and
    /// fallbacks, and with the providers' thresholds for short queries lifted.
    Search {
        /// Provider IDs whose items are searched.
        providers: Vec<String>,
        /// Sections whose providers are searched, whatever their ID.
        sections: Vec<SectionKind>,
    },
    /// Runs this command, which opens a view, and searches the view with the rest of the
    /// query.
    Command(ItemId),
}

impl ScopeTarget {
    /// A search over the items of one provider.
    pub fn provider(id: impl Into<String>) -> Self {
        Self::Search {
            providers: vec![id.into()],
            sections: Vec::new(),
        }
    }

    /// Whether a provider is searched in this scope.
    pub(crate) fn includes(&self, provider: &str, section: SectionKind) -> bool {
        match self {
            Self::Search {
                providers,
                sections,
            } => providers.iter().any(|p| p == provider) || sections.contains(&section),
            Self::Command(_) => false,
        }
    }
}

/// A scope as a provider or the engine declares it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeSpec {
    /// Stable ID, the key of the user's settings: `"files"`.
    pub id: String,
    /// Shown on the scope chip: "Files".
    pub title: String,
    /// The keywords that enter the scope, by default. A keyword of letters and digits needs a
    /// space (or Tab) after it; one of symbols only, such as `>`, works on its own.
    pub keywords: Vec<String>,
    /// Shown on the scope chip.
    pub icon: Icon,
    /// What it searches.
    pub target: ScopeTarget,
    /// The search field's placeholder while the scope is on, in sentence case: "Search
    /// files…". Without one the bar derives it from the title ("Search Files…"), which keeps
    /// the title's capitals, since a title may be a proper noun.
    pub placeholder: Option<String>,
}

impl ScopeSpec {
    /// A scope with these default keywords.
    pub fn new<S: AsRef<str>>(
        id: impl Into<String>,
        title: impl Into<String>,
        keywords: &[S],
        target: ScopeTarget,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            keywords: keywords.iter().map(|k| k.as_ref().to_owned()).collect(),
            icon: Icon::Glyph {
                name: "search".into(),
            },
            target,
            placeholder: None,
        }
    }

    /// Sets the search field's placeholder while the scope is on.
    #[must_use]
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    /// Sets the icon.
    #[must_use]
    pub fn with_icon(mut self, icon: Icon) -> Self {
        self.icon = icon;
        self
    }
}

/// A scope as the bar shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ScopeInfo {
    /// Stable ID; pass it to [`SearchEngine::search_in`](crate::SearchEngine::search_in).
    pub id: String,
    /// "Files".
    pub title: String,
    /// The keywords in effect, the user's if set; the first is the one to show.
    pub keywords: Vec<String>,
    /// Icon for the chip.
    pub icon: Icon,
    /// For scopes that search a command's view: the command to run. The bar runs it and
    /// searches the view it opens.
    pub command: Option<ItemId>,
    /// The search field's placeholder while the scope is on; without one the bar derives it
    /// from the title.
    pub placeholder: Option<String>,
}

/// A query that starts with a scope keyword.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ScopeMatch {
    /// The scope.
    pub scope: ScopeInfo,
    /// The query after the keyword and the space after it.
    pub rest: String,
}

/// The scopes that span several providers, which no single provider declares.
pub fn builtin_scopes() -> Vec<ScopeSpec> {
    vec![
        ScopeSpec::new(
            "commands",
            "Commands",
            &["cmd"],
            ScopeTarget::Search {
                providers: Vec::new(),
                sections: vec![SectionKind::Commands, SectionKind::SystemCommands],
            },
        )
        .with_icon(Icon::Glyph {
            name: "command".into(),
        })
        .with_placeholder("Search commands…"),
    ]
}

/// Scopes with the user's keywords applied: `overrides` maps scope IDs to keywords; an empty
/// list turns the scope off. Scopes keep their order; the first scope with an ID wins.
pub(crate) fn effective(
    specs: Vec<ScopeSpec>,
    overrides: &HashMap<String, Vec<String>>,
) -> Vec<(ScopeSpec, ScopeInfo)> {
    let mut scopes: Vec<(ScopeSpec, ScopeInfo)> = Vec::with_capacity(specs.len());
    for spec in specs {
        if scopes.iter().any(|(s, _)| s.id == spec.id) {
            continue;
        }
        let keywords: Vec<String> = overrides
            .get(&spec.id)
            .unwrap_or(&spec.keywords)
            .iter()
            .map(|k| k.trim().to_owned())
            .filter(|k| !k.is_empty() && !k.chars().any(char::is_whitespace))
            .collect();
        if keywords.is_empty() {
            continue;
        }
        let info = ScopeInfo {
            id: spec.id.clone(),
            title: spec.title.clone(),
            keywords,
            icon: spec.icon.clone(),
            command: match &spec.target {
                ScopeTarget::Command(id) => Some(id.clone()),
                ScopeTarget::Search { .. } => None,
            },
            placeholder: spec.placeholder.clone(),
        };
        scopes.push((spec, info));
    }
    scopes
}

/// Whether a keyword is made of symbols only, such as `>`: it needs no space after it.
fn is_symbolic(keyword: &str) -> bool {
    keyword.chars().all(|c| !c.is_alphanumeric())
}

/// The scope a query starts with, and the rest of the query. A keyword of letters must be
/// followed by whitespace (a Tab included); a symbol keyword may be followed by anything.
/// Keywords compare like search does (case and accents folded). The longest keyword wins, so
/// `files x` is not read as `f` followed by `iles x`.
pub(crate) fn parse(query: &str, scopes: &[(ScopeSpec, ScopeInfo)]) -> Option<ScopeMatch> {
    let query = query.trim_start();
    let mut best: Option<(usize, &ScopeInfo, &str)> = None;
    for (_, info) in scopes {
        for keyword in &info.keywords {
            let Some(rest) = strip_keyword(query, keyword) else {
                continue;
            };
            let len = keyword.chars().count();
            if best.is_none_or(|(best_len, _, _)| len > best_len) {
                best = Some((len, info, rest));
            }
        }
    }
    best.map(|(_, info, rest)| ScopeMatch {
        scope: info.clone(),
        rest: rest.trim_start().to_owned(),
    })
}

/// `query` without `keyword` at its start, if it starts with it as a scope keyword.
fn strip_keyword<'q>(query: &'q str, keyword: &str) -> Option<&'q str> {
    let count = keyword.chars().count();
    let end = query
        .char_indices()
        .nth(count)
        .map_or(query.len(), |(i, _)| i);
    let (head, rest) = query.split_at(end);
    if head.chars().count() != count || fold(head) != fold(keyword) {
        return None;
    }
    if is_symbolic(keyword) {
        return Some(rest);
    }
    rest.starts_with(char::is_whitespace).then_some(rest)
}

/// The scope to enter when the user presses Tab after `text`: the scope with this keyword,
/// else the first whose title or keyword starts with it (`fil` → Files). `None` for blank
/// text.
pub(crate) fn complete(text: &str, scopes: &[(ScopeSpec, ScopeInfo)]) -> Option<ScopeInfo> {
    let text = fold(text.trim());
    if text.is_empty() {
        return None;
    }
    let exact = scopes
        .iter()
        .find(|(_, info)| info.keywords.iter().any(|k| fold(k) == text));
    exact
        .or_else(|| {
            scopes.iter().find(|(_, info)| {
                fold(&info.title).starts_with(&text)
                    || info.keywords.iter().any(|k| fold(k).starts_with(&text))
            })
        })
        .map(|(_, info)| info.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scopes(overrides: &[(&str, &[&str])]) -> Vec<(ScopeSpec, ScopeInfo)> {
        let specs = vec![
            ScopeSpec::new(
                "files",
                "Files",
                &["f", "files"],
                ScopeTarget::provider("files"),
            ),
            ScopeSpec::new(
                "clipboard",
                "Clipboard History",
                &["c"],
                ScopeTarget::Command(ItemId::new("clipboard", "history")),
            ),
            ScopeSpec::new(
                "run",
                "Run Command",
                &[">"],
                ScopeTarget::Command(ItemId::new("run", "run")),
            ),
            ScopeSpec::new("files", "Duplicate", &["d"], ScopeTarget::provider("x")),
        ];
        let overrides = overrides
            .iter()
            .map(|(id, keywords)| {
                (
                    (*id).to_owned(),
                    keywords.iter().map(|k| (*k).to_owned()).collect(),
                )
            })
            .collect();
        effective(specs, &overrides)
    }

    fn parsed(query: &str) -> Option<(String, String)> {
        parse(query, &scopes(&[])).map(|m| (m.scope.id, m.rest))
    }

    #[test]
    fn keywords_need_a_space_symbols_do_not() {
        assert_eq!(
            parsed("f invoice"),
            Some(("files".into(), "invoice".into()))
        );
        assert_eq!(parsed("f "), Some(("files".into(), String::new())));
        assert_eq!(
            parsed("f\tinvoice"),
            Some(("files".into(), "invoice".into()))
        );
        assert_eq!(parsed("F  x"), Some(("files".into(), "x".into())));
        assert_eq!(
            parsed("files report"),
            Some(("files".into(), "report".into()))
        );
        assert_eq!(parsed("f"), None);
        assert_eq!(parsed("firefox"), None);
        assert_eq!(parsed("filesx y"), None);
        assert_eq!(parsed(">ls -la"), Some(("run".into(), "ls -la".into())));
        assert_eq!(parsed("> ls"), Some(("run".into(), "ls".into())));
        assert_eq!(parsed(">"), Some(("run".into(), String::new())));
        assert_eq!(parsed("a > b"), None);
    }

    #[test]
    fn command_scopes_name_their_command() {
        let found = parse("c hello", &scopes(&[])).expect("scope");
        assert_eq!(
            found.scope.command,
            Some(ItemId::new("clipboard", "history"))
        );
        assert_eq!(found.rest, "hello");
        assert_eq!(
            parse("f x", &scopes(&[])).expect("scope").scope.command,
            None
        );
    }

    #[test]
    fn first_scope_with_an_id_wins() {
        let all = scopes(&[]);
        assert_eq!(all.len(), 3);
        assert_eq!(parsed("d x"), None);
    }

    #[test]
    fn user_keywords_replace_or_turn_off() {
        let all = scopes(&[("files", &["fi", "bad word", ""]), ("clipboard", &[])]);
        assert_eq!(all.len(), 2, "clipboard is off");
        assert_eq!(all[0].1.keywords, ["fi"]);
        assert!(parse("f x", &all).is_none());
        assert_eq!(parse("fi x", &all).map(|m| m.rest), Some("x".into()));
        assert!(parse("c x", &all).is_none());
    }

    #[test]
    fn tab_completes_keywords_and_titles() {
        let all = scopes(&[]);
        let id = |text: &str| complete(text, &all).map(|info| info.id);
        assert_eq!(id("f"), Some("files".into()));
        assert_eq!(id("FIL"), Some("files".into()));
        assert_eq!(id("clip"), Some("clipboard".into()));
        assert_eq!(id(">"), Some("run".into()));
        assert_eq!(id("run"), Some("run".into()));
        assert_eq!(id("zzz"), None);
        assert_eq!(id("  "), None);
    }
}
