//! "Search the Web": a command and fallback that searches the query with a web search engine
//! in the default browser (BAR-7).

use spellbar_core::protocol::{ArgumentSpec, Icon};
use spellbar_core::providers::{Command, CommandsProvider};
use spellbar_core::{ActionContext, ActionError, ActionOutcome, Outcome, SectionKind};

/// A web search engine: a name and a URL with `{query}` where the search terms go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSearchEngine {
    /// Stable identifier for settings: `google`.
    pub id: &'static str,
    /// Display name.
    pub name: &'static str,
    /// Search URL with a `{query}` placeholder for the percent-encoded terms.
    pub url: &'static str,
}

impl WebSearchEngine {
    /// The engines offered in settings, the default first.
    pub const BUILT_IN: [Self; 7] = [
        Self::new(
            "google",
            "Google",
            "https://www.google.com/search?q={query}",
        ),
        Self::new(
            "duckduckgo",
            "DuckDuckGo",
            "https://duckduckgo.com/?q={query}",
        ),
        Self::new("bing", "Bing", "https://www.bing.com/search?q={query}"),
        Self::new(
            "brave",
            "Brave Search",
            "https://search.brave.com/search?q={query}",
        ),
        Self::new(
            "ecosia",
            "Ecosia",
            "https://www.ecosia.org/search?q={query}",
        ),
        Self::new(
            "startpage",
            "Startpage",
            "https://www.startpage.com/do/search?q={query}",
        ),
        Self::new("kagi", "Kagi", "https://kagi.com/search?q={query}"),
    ];

    const fn new(id: &'static str, name: &'static str, url: &'static str) -> Self {
        Self { id, name, url }
    }

    /// The default engine.
    pub const fn default_engine() -> &'static Self {
        &Self::BUILT_IN[0]
    }

    /// The engine with this ID.
    pub fn by_id(id: &str) -> Option<&'static Self> {
        Self::BUILT_IN.iter().find(|engine| engine.id == id)
    }

    /// The search URL for `query`.
    pub fn url_for(&self, query: &str) -> String {
        self.url.replace("{query}", &percent_encode(query.trim()))
    }
}

/// The web commands, searching with `engine`.
pub fn commands(engine: &'static WebSearchEngine) -> CommandsProvider {
    let search = Command::new(
        "search",
        "Search the Web",
        move |_: &str, context: &ActionContext| -> Result<Outcome, ActionError> {
            let query = context.arguments.first().map_or("", String::as_str);
            spellbar_platform::shell::open_url(&engine.url_for(query))?;
            Ok(ActionOutcome::Close.into())
        },
    )
    .with_subtitle(engine.name)
    .with_icon(Icon::Glyph {
        name: "globe".into(),
    })
    .with_keywords(&["web", "internet", "search engine", "browser", engine.name])
    .with_argument(ArgumentSpec::text("query", "Query"))
    .as_fallback();
    CommandsProvider::new("web", SectionKind::Commands, vec![search])
}

/// Percent-encodes everything but unreserved characters (RFC 3986), spaces as `+`, as search
/// forms do.
fn percent_encode(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len() * 3);
    for &byte in text.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                encoded.push(char::from(byte));
            }
            b' ' => encoded.push('+'),
            _ => {
                const HEX: &[u8; 16] = b"0123456789ABCDEF";
                encoded.push('%');
                encoded.push(char::from(HEX[usize::from(byte >> 4)]));
                encoded.push(char::from(HEX[usize::from(byte & 0xF)]));
            }
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_search_urls() {
        let google = WebSearchEngine::default_engine();
        assert_eq!(
            google.url_for("  rust traits & generics "),
            "https://www.google.com/search?q=rust+traits+%26+generics"
        );
        assert_eq!(
            WebSearchEngine::by_id("duckduckgo")
                .expect("engine")
                .url_for("ä/ö?#+"),
            "https://duckduckgo.com/?q=%C3%A4%2F%C3%B6%3F%23%2B"
        );
    }

    #[test]
    fn every_engine_url_is_valid() {
        for engine in &WebSearchEngine::BUILT_IN {
            assert!(engine.url.contains("{query}"), "{}", engine.id);
            spellbar_platform::shell::validate_url(&engine.url_for("a b")).expect(engine.id);
        }
        let ids: std::collections::HashSet<_> =
            WebSearchEngine::BUILT_IN.iter().map(|e| e.id).collect();
        assert_eq!(ids.len(), WebSearchEngine::BUILT_IN.len());
    }

    #[test]
    fn search_is_a_fallback_that_takes_the_query() {
        let provider = commands(WebSearchEngine::default_engine());
        let fallbacks = spellbar_core::Provider::fallbacks(&provider);
        assert_eq!(fallbacks.len(), 1);
        assert_eq!(fallbacks[0].id.as_str(), "web:search");
        assert_eq!(fallbacks[0].arguments[0].name, "query");
    }
}
