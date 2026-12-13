//! Searching the contents of files through the search index the operating system keeps
//! (FILE-6).
//!
//! Spellbar does not read documents itself: every system it runs on can keep an index of the
//! text inside the user's files, and [`system`] returns the one this machine has.
//!
//! | System | Index | How |
//! | --- | --- | --- |
//! | macOS | The metadata index | `MDQuery` on `kMDItemTextContent` and the display name, in the home folder |
//! | Windows | Windows Search | The `SystemIndex` catalog through its OLE DB provider (`Search.CollatorDSO`), `CONTAINS` in the user's folders |
//! | Linux | LocalSearch (Tracker) | SPARQL with `fts:match` on the miner's endpoint over D-Bus: `org.freedesktop.LocalSearch3`, or `org.freedesktop.Tracker3.Miner.Files` before version 3.8 |
//!
//! Each backend says whether it can answer ([`ContentIndex::availability`]): Windows Search may
//! be turned off, and many Linux desktops ship without LocalSearch. Queries are made of words
//! (each must occur, as the start of a word, in the text or the name), quoted phrases,
//! extensions and folders ([`ContentQuery`]); the query strings are built by pure functions
//! that are tested on every system. A search blocks, so callers run it on a worker thread and
//! hand it a [`Cancel`] that the next keystroke sets; backends check it between steps and
//! stop early.

#[cfg(any(target_os = "macos", test))]
mod macos_query;
#[cfg(any(target_os = "linux", test))]
mod sparql;
#[cfg(any(windows, test))]
mod windows_sql;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "linux")]
mod tracker;
#[cfg(windows)]
mod windows;

#[cfg(test)]
mod tests;

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use crate::Result;

/// The most results a backend is asked for.
pub const MAX_LIMIT: usize = 500;

/// What to look for in the contents of files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContentQuery {
    /// Words that must all occur, each as the start of a word, in a file's text (or its name,
    /// where the index searches names too).
    pub words: Vec<String>,
    /// Phrases that must occur as written, word for word.
    pub phrases: Vec<String>,
    /// Extensions without the dot, in lower case; empty for every file.
    pub extensions: Vec<String>,
    /// Folders to search below; empty for the user's home folder.
    pub folders: Vec<PathBuf>,
    /// The most results to return.
    pub limit: usize,
}

impl ContentQuery {
    /// A query for `text`'s words, at most `limit` results.
    pub fn words(text: &str, limit: usize) -> Self {
        Self {
            words: text.split_whitespace().map(str::to_owned).collect(),
            limit,
            ..Self::default()
        }
    }

    /// Whether there is nothing to look for.
    pub fn is_empty(&self) -> bool {
        self.terms().next().is_none()
    }

    /// The words and phrases, cleaned of characters the query languages give a meaning
    /// (quotes, wildcards, operators), without empty ones.
    pub(crate) fn terms(&self) -> impl Iterator<Item = Term> + '_ {
        let words = self.words.iter().map(|word| (word, false));
        let phrases = self.phrases.iter().map(|phrase| (phrase, true));
        words.chain(phrases).filter_map(|(text, phrase)| {
            let cleaned = clean_term(text);
            (!cleaned.is_empty()).then_some(Term {
                text: cleaned,
                phrase,
            })
        })
    }

    /// The limit, at least one and at most [`MAX_LIMIT`].
    pub(crate) fn clamped_limit(&self) -> usize {
        self.limit.clamp(1, MAX_LIMIT)
    }

    /// The extensions, cleaned to letters and digits.
    pub fn clean_extensions(&self) -> Vec<String> {
        let mut extensions: Vec<String> = self
            .extensions
            .iter()
            .map(|ext| {
                ext.trim_start_matches('.')
                    .chars()
                    .filter(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '+'))
                    .flat_map(char::to_lowercase)
                    .collect::<String>()
            })
            .filter(|ext| !ext.is_empty())
            .collect();
        extensions.sort();
        extensions.dedup();
        extensions
    }
}

/// A word or phrase to find, cleaned for a query language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Term {
    /// The text, without quotes, wildcards or backslashes; words of a phrase separated by
    /// single spaces.
    pub text: String,
    /// A phrase: the words in this order, not as prefixes.
    pub phrase: bool,
}

/// `text` without the characters query languages give a meaning, its words separated by
/// single spaces.
fn clean_term(text: &str) -> String {
    text.split(|c: char| {
        c.is_whitespace() || matches!(c, '"' | '*' | '?' | '\\' | '(' | ')' | '{' | '}' | '^')
    })
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" ")
}

/// A file whose contents matched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentMatch {
    /// The file.
    pub path: PathBuf,
    /// When the file last changed, when the index knows.
    pub modified: Option<SystemTime>,
    /// Text around the match, when the index gives it.
    pub snippet: Option<Snippet>,
    /// The text was recognised in an image (FILE-5).
    pub recognized: bool,
}

/// Text from a file around the words that matched.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snippet {
    /// The text, on one line.
    pub text: String,
    /// The matched words in [`text`](Self::text), as byte ranges, in order.
    pub highlights: Vec<Range<usize>>,
}

impl Snippet {
    /// A snippet from `source`, in which the index marked each match: `starts` before it,
    /// `ends` after it.
    pub fn from_marked(source: &str, starts: &str, ends: &str) -> Self {
        let mut snippet = Self::default();
        let mut rest = source;
        let mut open: Option<usize> = None;
        loop {
            // Inside a match only its end counts, outside only a start.
            let marker = if open.is_none() { starts } else { ends };
            let Some(at) = rest.find(marker) else {
                break;
            };
            push_single_line(&mut snippet.text, &rest[..at]);
            if open.is_none() {
                open = Some(snippet.text.len());
            } else if let Some(from) = open.take()
                && from < snippet.text.len()
            {
                snippet.highlights.push(from..snippet.text.len());
            }
            rest = &rest[at + marker.len()..];
        }
        push_single_line(&mut snippet.text, rest);
        let trimmed_start = snippet.text.len() - snippet.text.trim_start().len();
        if trimmed_start > 0 {
            snippet.text.drain(..trimmed_start);
            snippet.highlights.retain_mut(|range| {
                range.start = range.start.saturating_sub(trimmed_start);
                range.end = range.end.saturating_sub(trimmed_start);
                range.start < range.end
            });
        }
        snippet.text.truncate(snippet.text.trim_end().len());
        let len = snippet.text.len();
        snippet.highlights.retain_mut(|range| {
            range.end = range.end.min(len);
            range.start < range.end
        });
        snippet
    }
}

/// Appends `text` with line breaks and runs of white space as single spaces.
fn push_single_line(out: &mut String, text: &str) {
    for c in text.chars() {
        if c.is_whitespace() {
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
        } else if !c.is_control() {
            out.push(c);
        }
    }
}

/// Whether the index can answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Availability {
    /// It can.
    Available,
    /// It cannot; the reason is for the user ("Windows Search is turned off.").
    Unavailable(String),
}

impl Availability {
    /// Whether it can answer.
    pub fn is_available(&self) -> bool {
        matches!(self, Self::Available)
    }
}

/// Set when the search is no longer wanted, because the user typed on. Cheap to clone.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    /// A token that is not set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Stops the search.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Whether the search should stop.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// An index of file contents.
pub trait ContentIndex: Send + Sync {
    /// The index's name for the user: "the macOS metadata index", "Windows Search",
    /// "LocalSearch".
    fn name(&self) -> &'static str;

    /// Whether the index can answer now. May block briefly (a D-Bus round trip); call it off
    /// the UI thread.
    fn availability(&self) -> Availability;

    /// The files whose contents match `query`, best first where the index ranks them, at most
    /// `query.limit`. Blocks; returns what it has (or nothing) once `cancel` is set.
    ///
    /// # Errors
    ///
    /// When the index is not available or the query fails.
    fn search(&self, query: &ContentQuery, cancel: &Cancel) -> Result<Vec<ContentMatch>>;
}

/// The operating system's content index.
pub fn system() -> Arc<dyn ContentIndex> {
    #[cfg(target_os = "macos")]
    {
        Arc::new(macos::MetadataIndex::new())
    }
    #[cfg(windows)]
    {
        Arc::new(windows::WindowsSearch::new())
    }
    #[cfg(target_os = "linux")]
    {
        Arc::new(tracker::LocalSearch::new())
    }
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    {
        Arc::new(Unsupported)
    }
}

/// No content index on this system.
#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
struct Unsupported;

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
impl ContentIndex for Unsupported {
    fn name(&self) -> &'static str {
        "content index"
    }

    fn availability(&self) -> Availability {
        Availability::Unavailable("This system keeps no index of file contents.".into())
    }

    fn search(&self, _query: &ContentQuery, _cancel: &Cancel) -> Result<Vec<ContentMatch>> {
        Err(crate::Error::Unsupported("content search".into()))
    }
}

/// The user's home folder, the default place to search.
#[cfg_attr(
    not(any(target_os = "macos", windows, target_os = "linux")),
    expect(dead_code, reason = "no backend on this system")
)]
pub(crate) fn default_folders(query: &ContentQuery) -> Vec<PathBuf> {
    if query.folders.is_empty() {
        std::env::home_dir().into_iter().collect()
    } else {
        query.folders.clone()
    }
}
