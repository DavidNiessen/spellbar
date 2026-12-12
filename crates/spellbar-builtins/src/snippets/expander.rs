//! Text expansion: typing a snippet's keyword in any application replaces it with the
//! snippet.
//!
//! [`KeywordMatcher`] keeps the last few characters typed and reports when they end with a
//! keyword; it knows nothing about keyboards and is tested on its own. [`Expander`] feeds it
//! from the platform's key monitor and performs expansions.
//!
//! Rules:
//!
//! - A keyword that starts with a letter or digit only matches at the start of a word, so
//!   `sig` does not fire inside `design`. Keywords that start with other characters, such as
//!   `;sig`, match anywhere.
//! - "Immediately" expands as soon as the keyword's last character is typed. "After
//!   delimiter" waits for a space or punctuation, which stays after the expansion.
//! - Anything that may move the caret (arrows, clicks, shortcuts, another window, Enter, Tab)
//!   forgets what was typed. Backspace forgets the last character.
//! - When several keywords match, the longest wins.
//!
//! Typed text stays in memory only, at most as long as the longest keyword plus one
//! character, and is never logged.

use std::sync::{Arc, Mutex, PoisonError};

use spellbar_platform::keyboard::KeyEvent;

use super::file::{ExpansionSettings, Snippet, Trigger};
use super::{Delivery, Snippets, caret_byte};
use crate::clipboard::DEFAULT_EXCLUDED_APPS;

/// A keyword that was just typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    /// The snippet to insert.
    pub snippet_id: String,
    /// Characters to delete before inserting: the keyword, plus the delimiter if any.
    pub delete: usize,
    /// The delimiter that ended the keyword, to type again after the snippet.
    pub delimiter: Option<String>,
}

#[derive(Debug, Clone)]
struct Keyword {
    chars: Vec<char>,
    snippet_id: String,
    trigger: Trigger,
    /// Whether it may only match at the start of a word.
    word_start: bool,
}

/// Finds keywords at the end of what the user types.
#[derive(Debug, Clone, Default)]
pub struct KeywordMatcher {
    /// Longest first, so the longest match wins.
    keywords: Vec<Keyword>,
    longest: usize,
    typed: Vec<char>,
    /// Whether `typed` starts where typing (re)started, so its first character follows
    /// nothing known; otherwise older characters were dropped.
    from_start: bool,
}

impl KeywordMatcher {
    /// A matcher for the keywords of `snippets` that expand.
    pub fn new(snippets: &[Snippet], settings: &ExpansionSettings) -> Self {
        let mut keywords: Vec<Keyword> = snippets
            .iter()
            .filter(|snippet| snippet.expand)
            .filter_map(|snippet| {
                let keyword = snippet.keyword.as_ref()?;
                let chars: Vec<char> = keyword.chars().collect();
                Some(Keyword {
                    word_start: chars.first().is_some_and(|c| c.is_alphanumeric()),
                    chars,
                    snippet_id: snippet.id.clone(),
                    trigger: snippet.trigger.unwrap_or(settings.trigger),
                })
            })
            .collect();
        keywords.sort_by_key(|keyword| std::cmp::Reverse(keyword.chars.len()));
        let longest = keywords.first().map_or(0, |k| k.chars.len());
        Self {
            keywords,
            longest,
            typed: Vec::new(),
            from_start: true,
        }
    }

    /// Whether there is anything to match.
    pub fn is_empty(&self) -> bool {
        self.keywords.is_empty()
    }

    /// Forgets what was typed.
    pub fn reset(&mut self) {
        self.typed.clear();
        self.from_start = true;
    }

    /// Takes one event and returns the keyword it completed, if any.
    pub fn feed(&mut self, event: &KeyEvent) -> Option<Match> {
        match event {
            KeyEvent::Text(text) => {
                for c in text.chars() {
                    self.push(c);
                }
                let found = self.find();
                if found.is_some() {
                    self.reset();
                }
                found
            }
            KeyEvent::Backspace => {
                self.typed.pop();
                None
            }
            _ => {
                self.reset();
                None
            }
        }
    }

    fn push(&mut self, c: char) {
        self.typed.push(c);
        // Room for the longest keyword, a delimiter and the character before them.
        let keep = self.longest + 2;
        if self.typed.len() > keep {
            let excess = self.typed.len() - keep;
            self.typed.drain(..excess);
            self.from_start = false;
        }
    }

    fn find(&self) -> Option<Match> {
        let last = *self.typed.last()?;
        let ends_with_delimiter = is_delimiter(last);
        self.keywords.iter().find_map(|keyword| {
            let (end, delimiter) = match keyword.trigger {
                Trigger::Immediately => (self.typed.len(), None),
                Trigger::AfterDelimiter if ends_with_delimiter => {
                    (self.typed.len() - 1, Some(last.to_string()))
                }
                Trigger::AfterDelimiter => return None,
            };
            let start = end.checked_sub(keyword.chars.len())?;
            if self.typed[start..end] != keyword.chars[..] {
                return None;
            }
            if keyword.word_start {
                let at_word_start = match start.checked_sub(1) {
                    Some(before) => !self.typed[before].is_alphanumeric(),
                    None => self.from_start,
                };
                if !at_word_start {
                    return None;
                }
            }
            Some(Match {
                snippet_id: keyword.snippet_id.clone(),
                delete: keyword.chars.len() + usize::from(delimiter.is_some()),
                delimiter,
            })
        })
    }
}

/// Whether `c` ends a keyword for "after delimiter" snippets.
fn is_delimiter(c: char) -> bool {
    c.is_whitespace()
        || c.is_ascii_punctuation()
        || matches!(c, '«' | '»' | '“' | '”' | '‘' | '’' | '…')
}

/// Expands keywords as the user types. Feed it every [`KeyEvent`], for example from a
/// [`KeyboardWatch`](crate::keyboard::KeyboardWatch).
pub struct Expander {
    snippets: Arc<Snippets>,
    state: Mutex<State>,
}

impl std::fmt::Debug for Expander {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Expander").finish_non_exhaustive()
    }
}

/// The matcher and the snippets it was built from.
struct State {
    matcher: KeywordMatcher,
    built_from: Option<Arc<[Snippet]>>,
    settings: ExpansionSettings,
}

impl Expander {
    /// Expands the keywords of `snippets`' store, following its changes.
    pub fn new(snippets: Arc<Snippets>) -> Self {
        Self {
            snippets,
            state: Mutex::new(State {
                matcher: KeywordMatcher::default(),
                built_from: None,
                settings: ExpansionSettings::default(),
            }),
        }
    }

    /// Takes one key event, and expands the keyword it completes.
    pub fn handle(&self, event: &KeyEvent) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let current = self.snippets.store().snippets();
        if !state
            .built_from
            .as_ref()
            .is_some_and(|built| Arc::ptr_eq(built, &current))
        {
            state.settings = self.snippets.store().settings();
            state.matcher = KeywordMatcher::new(&current, &state.settings);
            state.built_from = Some(current);
        }
        if !state.settings.enabled || state.matcher.is_empty() {
            return;
        }
        let Some(found) = state.matcher.feed(event) else {
            return;
        };
        let excluded = state.settings.exclude_apps.clone();
        drop(state);
        expand(&self.snippets, &found, &excluded);
    }
}

/// Replaces a typed keyword with its snippet.
fn expand(snippets: &Arc<Snippets>, found: &Match, excluded: &[String]) {
    if snippets.host().has_focus() {
        return;
    }
    let app = spellbar_platform::keyboard::frontmost_app();
    if let Some(app) = &app {
        let defaults = DEFAULT_EXCLUDED_APPS.iter().copied();
        let user = excluded.iter().map(String::as_str);
        if app.is_one_of(defaults.chain(user)) {
            return;
        }
    }
    let Some(snippet) = snippets.store().get(&found.snippet_id) else {
        return;
    };
    let host = snippets.host();
    let template = match snippets.template(&snippet) {
        Ok(template) => template,
        Err(error) => return host.show_failure(&error),
    };
    let needs_answers = template
        .arguments()
        .iter()
        .any(|spec| spec.default.is_none());
    if let Err(error) = host.delete_backwards(found.delete) {
        log::warn!("could not remove a typed keyword: {error}");
        return;
    }
    if needs_answers {
        host.show_view(Box::new(snippets.arguments_form(
            &snippet,
            template,
            Delivery::Paste,
        )));
        return;
    }
    let mut rendered = match snippets.render(&template, &spellbar_placeholders::Arguments::new()) {
        Ok(rendered) => rendered,
        Err(error) => return host.show_failure(&error),
    };
    let caret = caret_byte(&rendered);
    if let Some(delimiter) = &found.delimiter {
        rendered.text.push_str(delimiter);
    }
    if let Err(error) = host.insert(&rendered.text, caret) {
        log::warn!("could not expand a snippet: {error}");
        host.show_failure("Could Not Expand Snippet");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snippet(id: &str, keyword: &str, trigger: Option<Trigger>) -> Snippet {
        Snippet {
            id: id.into(),
            name: id.into(),
            keyword: Some(keyword.into()),
            text: "x".into(),
            expand: true,
            trigger,
        }
    }

    fn matcher(snippets: &[Snippet], trigger: Trigger) -> KeywordMatcher {
        KeywordMatcher::new(
            snippets,
            &ExpansionSettings {
                trigger,
                ..ExpansionSettings::default()
            },
        )
    }

    fn typed(matcher: &mut KeywordMatcher, text: &str) -> Option<Match> {
        let mut found = None;
        for c in text.chars() {
            if let Some(m) = matcher.feed(&KeyEvent::Text(c.to_string())) {
                found = Some(m);
            }
        }
        found
    }

    #[test]
    fn immediate_keywords_expand_on_their_last_character() {
        let mut m = matcher(&[snippet("sig", ";sig", None)], Trigger::Immediately);
        assert_eq!(
            typed(&mut m, "hello ;sig"),
            Some(Match {
                snippet_id: "sig".into(),
                delete: 4,
                delimiter: None,
            })
        );
        // Punctuation keywords match inside words too.
        assert!(typed(&mut m, "abc;sig").is_some());
    }

    #[test]
    fn word_keywords_need_a_word_start() {
        let mut m = matcher(&[snippet("sig", "sig", None)], Trigger::Immediately);
        assert_eq!(typed(&mut m, "design"), None);
        m.reset();
        assert!(typed(&mut m, "sig").is_some());
        assert!(typed(&mut m, "a sig").is_some());
        // After older characters were dropped, the one before the keyword still counts.
        let mut m = matcher(&[snippet("sig", "sig", None)], Trigger::Immediately);
        assert_eq!(typed(&mut m, "a long text before design"), None);
    }

    #[test]
    fn delimiter_keywords_wait_and_keep_the_delimiter() {
        let mut m = matcher(&[snippet("addr", "addr", None)], Trigger::AfterDelimiter);
        assert_eq!(typed(&mut m, "addr"), None);
        assert_eq!(
            typed(&mut m, ","),
            Some(Match {
                snippet_id: "addr".into(),
                delete: 5,
                delimiter: Some(",".into()),
            })
        );
        assert_eq!(typed(&mut m, "address "), None);
    }

    #[test]
    fn per_snippet_triggers_override_the_default() {
        let mut m = matcher(
            &[snippet("a", ";a", Some(Trigger::AfterDelimiter))],
            Trigger::Immediately,
        );
        assert_eq!(typed(&mut m, ";a"), None);
        assert!(typed(&mut m, " ").is_some());
    }

    #[test]
    fn editing_and_moving_change_what_counts() {
        let mut m = matcher(&[snippet("sig", ";sig", None)], Trigger::Immediately);
        typed(&mut m, ";six");
        m.feed(&KeyEvent::Backspace);
        m.feed(&KeyEvent::Backspace);
        assert!(typed(&mut m, "ig").is_some());

        typed(&mut m, ";si");
        m.feed(&KeyEvent::Enter);
        assert_eq!(typed(&mut m, "g"), None);
    }

    #[test]
    fn the_longest_keyword_wins_and_disabled_ones_never_match() {
        let mut quiet = snippet("quiet", ";q", None);
        quiet.expand = false;
        let mut m = matcher(
            &[
                snippet("short", "dd", None),
                snippet("long", ";dd", None),
                quiet,
            ],
            Trigger::Immediately,
        );
        assert_eq!(
            typed(&mut m, ";dd").map(|m| m.snippet_id),
            Some("long".into())
        );
        assert_eq!(typed(&mut m, " ;q"), None);
    }

    #[test]
    fn multi_character_events_and_unicode() {
        let mut m = matcher(&[snippet("e", ";é", None)], Trigger::Immediately);
        assert_eq!(
            m.feed(&KeyEvent::Text(";é".into())).map(|m| m.delete),
            Some(2)
        );
    }

    mod expanding {
        use super::super::*;
        use crate::snippets::testing::{Call, FakeHost, snippets_with};

        fn found(snippets: &Snippets, name: &str, delete: usize, delimiter: Option<&str>) -> Match {
            let snippet = snippets.store().find(name).expect("the snippet exists");
            Match {
                snippet_id: snippet.id,
                delete,
                delimiter: delimiter.map(ToOwned::to_owned),
            }
        }

        #[test]
        fn the_keyword_is_replaced_and_the_delimiter_kept() {
            let (snippets, host, _dir) = snippets_with(
                "replace",
                FakeHost::default(),
                &[("Hi", ";hi", "Hello {cursor}there")],
            );
            expand(&snippets, &found(&snippets, "Hi", 3, Some(".")), &[]);
            assert_eq!(
                host.calls(),
                [
                    Call::DeleteBackwards(3),
                    Call::Insert("Hello there.".into(), Some(6)),
                ]
            );
        }

        #[test]
        fn nothing_expands_in_the_apps_own_windows() {
            let host = FakeHost {
                focused: true,
                ..FakeHost::default()
            };
            let (snippets, host, _dir) = snippets_with("focus", host, &[("Hi", ";hi", "Hello")]);
            expand(&snippets, &found(&snippets, "Hi", 3, None), &[]);
            assert_eq!(host.calls(), []);
        }

        #[test]
        fn a_failed_insert_is_reported_as_a_failure() {
            let host = FakeHost {
                fail_insert: true,
                ..FakeHost::default()
            };
            let (snippets, host, _dir) = snippets_with("failure", host, &[("Hi", ";hi", "Hello")]);
            expand(&snippets, &found(&snippets, "Hi", 3, None), &[]);
            assert_eq!(
                host.calls(),
                [
                    Call::DeleteBackwards(3),
                    Call::Insert("Hello".into(), None),
                    Call::Failure("Could Not Expand Snippet".into()),
                ]
            );
        }

        #[test]
        fn arguments_without_defaults_are_asked_for() {
            let (snippets, host, _dir) = snippets_with(
                "arguments",
                FakeHost::default(),
                &[
                    ("Meet", ";m", "Meeting with {argument name=\"who\"}"),
                    ("Greet", ";g", "Hi {argument name=\"who\" default=\"all\"}"),
                ],
            );
            expand(&snippets, &found(&snippets, "Meet", 2, None), &[]);
            expand(&snippets, &found(&snippets, "Greet", 2, None), &[]);
            assert_eq!(
                host.calls(),
                [
                    Call::DeleteBackwards(2),
                    Call::ShowView("Meet".into()),
                    Call::DeleteBackwards(2),
                    Call::Insert("Hi all".into(), None),
                ]
            );
        }
    }
}
