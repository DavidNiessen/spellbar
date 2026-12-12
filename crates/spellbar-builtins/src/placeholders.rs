//! Where placeholders such as `{clipboard}`, `{snippet}` and `{calculator}` get their values,
//! for every built-in that renders templates (snippets, quicklinks).

use std::sync::Arc;

use spellbar_placeholders::Context;
use spellbar_placeholders::jiff::{self, ZonedDateTime};

use crate::clipboard::ClipboardService;
use crate::snippets::SnippetStore;

/// The app's sources of placeholder values. Cheap to clone.
#[derive(Clone, Default)]
pub struct PlaceholderSources {
    /// Clipboard history, for `{clipboard offset=N}`; without it only the current clipboard
    /// is available.
    pub clipboard: Option<Arc<ClipboardService>>,
    /// Snippets, for `{snippet name="..."}`.
    pub snippets: Option<Arc<SnippetStore>>,
    calculator: spellbar_calc::Calculator,
}

impl std::fmt::Debug for PlaceholderSources {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlaceholderSources")
            .field("clipboard", &self.clipboard.is_some())
            .field("snippets", &self.snippets.is_some())
            .finish_non_exhaustive()
    }
}

impl PlaceholderSources {
    /// Sources reading `clipboard` history and `snippets`, when the app has them.
    pub fn new(
        clipboard: Option<Arc<ClipboardService>>,
        snippets: Option<Arc<SnippetStore>>,
    ) -> Self {
        Self {
            clipboard,
            snippets,
            calculator: spellbar_calc::Calculator::default(),
        }
    }

    /// A rendering context that asks `selection` for the selected text.
    pub(crate) fn context<'a>(
        &'a self,
        selection: &'a (dyn Fn() -> Option<String> + 'a),
    ) -> impl Context + 'a {
        RenderContext {
            sources: self,
            selection,
        }
    }

    /// The text of the snippet a `{snippet name="..."}` placeholder means.
    pub(crate) fn snippet_text(&self, name: &str) -> Option<String> {
        self.snippets
            .as_ref()?
            .find(name)
            .map(|snippet| snippet.text)
    }
}

struct RenderContext<'a> {
    sources: &'a PlaceholderSources,
    selection: &'a (dyn Fn() -> Option<String> + 'a),
}

impl Context for RenderContext<'_> {
    fn now(&self) -> ZonedDateTime {
        jiff::Timestamp::now().to_zoned_datetime(jiff::tz::TimeZone::system())
    }

    fn clipboard(&self, offset: usize) -> Option<String> {
        if let Some(history) = &self.sources.clipboard
            && history.is_watching()
        {
            return history.recent_text(offset);
        }
        if offset > 0 {
            return None;
        }
        spellbar_platform::clipboard::Clipboard::new()
            .ok()?
            .read_text()
    }

    fn selection(&self) -> Option<String> {
        (self.selection)()
    }

    fn snippet(&self, name: &str) -> Option<String> {
        self.sources.snippet_text(name)
    }

    fn calculate(&self, expression: &str) -> Option<String> {
        self.sources
            .calculator
            .evaluate(expression)
            .map(|answer| answer.raw)
    }

    fn random_u64(&self) -> u64 {
        let mut bytes = [0; 8];
        if getrandom::fill(&mut bytes).is_err() {
            // The OS random source failing is next to impossible; fall back to the clock.
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            #[allow(clippy::cast_possible_truncation, reason = "only the low bits matter")]
            return nanos as u64;
        }
        u64::from_le_bytes(bytes)
    }
}
