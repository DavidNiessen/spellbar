//! Context awareness (BAR-15): what the user was doing when the bar opened, and the keys
//! ranking learns it under.
//!
//! The app reads the context each time the bar opens and hands it to
//! [`SearchEngine::set_context`](crate::SearchEngine::set_context). Each pick is then
//! learned under every key of the context (see [`SearchContext::keys`]), locally, in the
//! store, and items picked in the same context before rank higher and are suggested before
//! anything is typed. The context itself is never stored: only its keys, with the items
//! picked under them. Selected text is reduced to whether there is any.

use serde::{Deserialize, Serialize};

/// The application in front when the bar opened.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ContextApp {
    /// A stable identifier: the bundle identifier on macOS, the executable's path on
    /// Windows, the `WM_CLASS` class on X11.
    pub id: String,
    /// A name to show.
    pub name: String,
}

/// The git repository the window in front shows.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ContextRepository {
    /// Its folder.
    pub path: String,
    /// The folder's name.
    pub name: String,
}

/// What the user was doing when the bar opened. Every part is optional: the app fills in
/// what the platform can tell.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct SearchContext {
    /// The application in front.
    pub app: Option<ContextApp>,
    /// Whether text was selected in it.
    pub selection: bool,
    /// The host of the web page in front, lowercase, without a leading `www.`.
    pub host: Option<String>,
    /// The git repository the window in front shows.
    pub repository: Option<ContextRepository>,
}

/// One key of a context, with the words that explain it ("in Firefox").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextKey {
    /// What the store learns under: `app:<id>`, `selection`, `host:<host>`, `repo:<path>`.
    pub key: String,
    /// How a ranking explanation or section heading names it: "in Firefox", "with text
    /// selected", "on github.com", "in the spellbar repository".
    pub label: String,
}

impl SearchContext {
    /// Whether nothing is known.
    pub fn is_empty(&self) -> bool {
        self.keys().is_empty()
    }

    /// The keys picks are learned under, the most specific first: repository, web site,
    /// selection, application.
    pub fn keys(&self) -> Vec<ContextKey> {
        let mut keys = Vec::new();
        if let Some(repository) = &self.repository
            && !repository.path.is_empty()
        {
            keys.push(ContextKey {
                key: format!("repo:{}", repository.path),
                label: format!("in the {} repository", repository.name),
            });
        }
        if let Some(host) = self.host.as_deref().map(normalize_host)
            && !host.is_empty()
        {
            keys.push(ContextKey {
                label: format!("on {host}"),
                key: format!("host:{host}"),
            });
        }
        if self.selection {
            keys.push(ContextKey {
                key: "selection".to_owned(),
                label: "with text selected".to_owned(),
            });
        }
        if let Some(app) = &self.app
            && !app.id.is_empty()
        {
            let name = if app.name.trim().is_empty() {
                &app.id
            } else {
                &app.name
            };
            keys.push(ContextKey {
                key: format!("app:{}", app.id),
                label: format!("in {name}"),
            });
        }
        keys
    }
}

/// `WWW.Example.com.` → `example.com`.
fn normalize_host(host: &str) -> String {
    let host = host.trim().trim_end_matches('.').to_lowercase();
    host.strip_prefix("www.")
        .map_or(host.clone(), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_go_from_specific_to_general() {
        let context = SearchContext {
            app: Some(ContextApp {
                id: "code".into(),
                name: "Visual Studio Code".into(),
            }),
            selection: true,
            host: Some("WWW.GitHub.com".into()),
            repository: Some(ContextRepository {
                path: "/src/spellbar".into(),
                name: "spellbar".into(),
            }),
        };
        let keys: Vec<(String, String)> = context
            .keys()
            .into_iter()
            .map(|k| (k.key, k.label))
            .collect();
        assert_eq!(
            keys,
            [
                (
                    "repo:/src/spellbar".to_owned(),
                    "in the spellbar repository".to_owned()
                ),
                ("host:github.com".to_owned(), "on github.com".to_owned()),
                ("selection".to_owned(), "with text selected".to_owned()),
                ("app:code".to_owned(), "in Visual Studio Code".to_owned()),
            ]
        );
    }

    #[test]
    fn an_empty_context_has_no_keys() {
        assert!(SearchContext::default().is_empty());
        let blank = SearchContext {
            app: Some(ContextApp {
                id: String::new(),
                name: "x".into(),
            }),
            host: Some("  ".into()),
            ..SearchContext::default()
        };
        assert!(blank.is_empty());
        let unnamed = SearchContext {
            app: Some(ContextApp {
                id: "xterm".into(),
                name: " ".into(),
            }),
            ..SearchContext::default()
        };
        assert_eq!(unnamed.keys()[0].label, "in xterm");
    }
}
