//! Dictionary (DICT-1) and definitions typed in root search (BAR-4).
//!
//! On macOS words are looked up in the system's dictionaries. Elsewhere, and on macOS for
//! words the system does not know, Spellbar uses Open English WordNet: downloaded once, when
//! the user asks for it, from the project's release (see [`pack`]), and read from the data
//! folder afterwards without any network. It gives definitions, examples, synonyms and the
//! spelling suggestions offered for a word it does not know.
//!
//! "Define Word" shows a word's definition; typing `define serendipity` (or
//! `meaning of …`, `… definition`) in root search answers inline with the first meaning.

pub mod pack;
#[cfg(test)]
mod tests;
mod view;
pub mod wordnet;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use spellbar_core::protocol::{Accessory, ActionSpec as Action, ArgumentSpec, Icon};
use spellbar_core::providers::{Command, CommandsProvider};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Item, ItemId, ItemKind, Outcome, Provider,
    SectionKind, ViewNotifier,
};

pub use view::DefinitionView;
pub use wordnet::{Definition, Meaning, PartOfSpeech, WordNet};

/// Provider ID of the dictionary commands and answers.
pub const PROVIDER: &str = "dictionary";
/// ID of the inline answer.
const ANSWER_ID: &str = "dictionary:answer";
/// The longest definition an inline answer shows.
const ANSWER_LENGTH: usize = 160;
/// Spelling suggestions offered for an unknown word.
const SUGGESTIONS: usize = 6;
/// Open lists told about the download; older ones are forgotten.
const MAX_NOTIFIERS: usize = 8;

/// What the dictionary needs from the app.
pub trait DictionaryHost: Send + Sync {
    /// The system dictionary's definition of `word`, as plain text, where the system has a
    /// dictionary and knows the word.
    fn system_definition(&self, word: &str) -> Option<String>;
    /// Downloads `url`, telling `progress` the bytes received so far and the total, when
    /// known.
    ///
    /// # Errors
    ///
    /// When the download fails, as a message for the user.
    fn download(&self, url: &str, progress: &dyn Fn(u64, Option<u64>)) -> Result<Vec<u8>, String>;
}

/// What a lookup found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    /// The system dictionary's text.
    System {
        /// The word looked up.
        word: String,
        /// The definition, as plain text.
        text: String,
    },
    /// The downloaded dictionary's meanings.
    WordNet(Definition),
    /// No dictionary knows the word; perhaps one of these was meant.
    NotFound {
        /// The word looked up.
        word: String,
        /// Words spelled like it.
        suggestions: Vec<String>,
    },
    /// There is no dictionary to look in: the system has none and the download is missing.
    NoDictionary {
        /// The word looked up.
        word: String,
    },
}

/// Where the download stands.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Download {
    /// Not started.
    #[default]
    Idle,
    /// Bytes received, and the total when known.
    Running(u64, Option<u64>),
    /// Unpacking.
    Installing,
    /// It failed.
    Failed(String),
}

struct State {
    wordnet: Option<Arc<WordNet>>,
    download: Download,
    /// The last inline answer, so that typing does not look the word up again.
    answer: Option<(String, Option<Item>)>,
}

/// The dictionaries.
pub struct Dictionary {
    host: Arc<dyn DictionaryHost>,
    /// Where the downloaded dictionary lives.
    dir: PathBuf,
    /// Where it comes from, and its checksum: [`pack::URL`] and [`pack::SHA256`] but in tests.
    source: (String, String),
    state: Mutex<State>,
    notifiers: Mutex<Vec<ViewNotifier>>,
}

impl std::fmt::Debug for Dictionary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Dictionary")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Dictionary {
    /// The system dictionary, and the downloaded one in `dir` once it is there.
    pub fn new(host: Arc<dyn DictionaryHost>, dir: PathBuf) -> Arc<Self> {
        Self::with_source(host, dir, pack::URL, pack::SHA256)
    }

    /// A dictionary downloaded from `url` with the checksum `sha256`, for tests.
    pub fn with_source(
        host: Arc<dyn DictionaryHost>,
        dir: PathBuf,
        url: &str,
        sha256: &str,
    ) -> Arc<Self> {
        let wordnet = WordNet::open(&pack::location(&dir)).map(Arc::new);
        Arc::new(Self {
            host,
            dir,
            source: (url.to_owned(), sha256.to_owned()),
            state: Mutex::new(State {
                wordnet,
                download: Download::Idle,
                answer: None,
            }),
            notifiers: Mutex::new(Vec::new()),
        })
    }

    /// Whether the downloaded dictionary is there.
    pub fn is_installed(&self) -> bool {
        lock(&self.state).wordnet.is_some()
    }

    /// Where the download stands.
    pub fn download_state(&self) -> Download {
        lock(&self.state).download.clone()
    }

    /// Looks `word` up: in the system's dictionary, then in the downloaded one.
    pub fn lookup(&self, word: &str) -> Lookup {
        self.find(word, SUGGESTIONS)
    }

    /// Looks `word` up, suggesting at most `suggestions` spellings when it is unknown.
    fn find(&self, word: &str, suggestions: usize) -> Lookup {
        let word = word.trim();
        if let Some(text) = self.host.system_definition(word) {
            return Lookup::System {
                word: word.to_owned(),
                text,
            };
        }
        let Some(wordnet) = lock(&self.state).wordnet.clone() else {
            return Lookup::NoDictionary {
                word: word.to_owned(),
            };
        };
        match wordnet.define(word) {
            Some(definition) if !definition.meanings.is_empty() => Lookup::WordNet(definition),
            _ => Lookup::NotFound {
                word: word.to_owned(),
                suggestions: if suggestions == 0 {
                    Vec::new()
                } else {
                    wordnet.suggestions(word, suggestions)
                },
            },
        }
    }

    /// Downloads and installs the dictionary on a thread of its own, unless that runs
    /// already or it is installed.
    pub fn download_in_background(self: &Arc<Self>) {
        {
            let mut state = lock(&self.state);
            if state.wordnet.is_some()
                || matches!(state.download, Download::Running(..) | Download::Installing)
            {
                return;
            }
            state.download = Download::Running(0, None);
        }
        self.changed();
        let dictionary = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("dictionary-download".into())
            .spawn(move || dictionary.download());
        if let Err(error) = spawned {
            lock(&self.state).download = Download::Failed(error.to_string());
        }
    }

    /// Downloads and installs the dictionary. Blocking; tests call it directly.
    pub fn download(&self) {
        let (url, sha256) = self.source.clone();
        let last_shown = Mutex::new(0u64);
        let progress = |done: u64, total: Option<u64>| {
            lock(&self.state).download = Download::Running(done, total);
            // A few updates a second are plenty.
            let mut shown = lock(&last_shown);
            if done.saturating_sub(*shown) >= 256 * 1024 || total == Some(done) {
                *shown = done;
                drop(shown);
                self.changed();
            }
        };
        let result = self.host.download(&url, &progress).and_then(|archive| {
            lock(&self.state).download = Download::Installing;
            self.changed();
            pack::install(&archive, &self.dir, &sha256)
        });
        {
            let mut state = lock(&self.state);
            match result {
                Ok(()) => match WordNet::open(&pack::location(&self.dir)) {
                    Some(wordnet) => {
                        state.wordnet = Some(Arc::new(wordnet));
                        state.download = Download::Idle;
                        state.answer = None;
                    }
                    None => {
                        state.download =
                            Download::Failed("The dictionary could not be opened.".into());
                    }
                },
                Err(message) => {
                    log::warn!("could not install the dictionary: {message}");
                    state.download = Download::Failed(message);
                }
            }
        }
        self.changed();
    }

    fn attach(&self, notifier: ViewNotifier) {
        let mut notifiers = lock(&self.notifiers);
        notifiers.push(notifier);
        let excess = notifiers.len().saturating_sub(MAX_NOTIFIERS);
        notifiers.drain(..excess);
    }

    fn changed(&self) {
        for notifier in lock(&self.notifiers).iter() {
            notifier.notify();
        }
    }
}

/// The word of a query that asks for a definition: `define x`, `definition of x`,
/// `meaning of x`, `x meaning`, `x definition`. One to three words of letters.
pub fn word_of_query(query: &str) -> Option<&str> {
    let query = query.trim();
    let lower = query.to_lowercase();
    let mut word = None;
    for prefix in ["define ", "definition of ", "meaning of ", "def "] {
        if lower.starts_with(prefix) {
            word = query.get(prefix.len()..);
            break;
        }
    }
    if word.is_none() {
        for suffix in [" meaning", " definition", " define"] {
            if lower.ends_with(suffix) {
                word = query.get(..query.len() - suffix.len());
                break;
            }
        }
    }
    let word = word?.trim();
    let words = word.split_whitespace().count();
    let letters = word
        .chars()
        .all(|c| c.is_alphabetic() || c == '-' || c == '\'' || c == ' ');
    (letters && (1..=3).contains(&words)).then_some(word)
}

/// The definition, shortened to fit an answer: whole words, with an ellipsis.
fn shorten(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= ANSWER_LENGTH {
        return text;
    }
    let mut short: String = text.chars().take(ANSWER_LENGTH).collect();
    if let Some(space) = short.rfind(' ') {
        short.truncate(space);
    }
    format!("{}…", short.trim_end_matches([',', ';', ':']))
}

/// `definition` without the subject it opens with, such as “(American football)”, which
/// would take the room an answer has.
fn without_domain(definition: &str) -> &str {
    definition
        .strip_prefix('(')
        .and_then(|rest| rest.split_once(") "))
        .map_or(definition, |(_, rest)| rest)
}

/// The first line of a system definition that says what the word means, past its headword
/// and pronunciation.
fn first_sense(text: &str) -> String {
    let parts: Vec<&str> = text.split(" | ").collect();
    let body = parts.last().copied().unwrap_or(text);
    shorten(body)
}

fn glyph() -> Icon {
    Icon::Glyph {
        name: "book".into(),
    }
}

const SHOW: &str = "show";
const COPY: &str = "copy";

/// The dictionary's commands and inline answers.
#[derive(Debug)]
pub struct DictionaryProvider {
    dictionary: Arc<Dictionary>,
    commands: CommandsProvider,
}

impl DictionaryProvider {
    /// "Define Word" and definitions in root search, from `dictionary`.
    pub fn new(dictionary: &Arc<Dictionary>) -> Self {
        let define = {
            let dictionary = Arc::clone(dictionary);
            Command::new(
                "define",
                "Define Word",
                move |_: &str, context: &ActionContext| {
                    let word = context.arguments.first().map_or("", |word| word.trim());
                    if word.is_empty() {
                        return Err(ActionError::InvalidArgument {
                            argument: "word".into(),
                            reason: "Type a word to define".into(),
                        });
                    }
                    Ok(Outcome::Push(Box::new(DefinitionView::new(
                        Arc::clone(&dictionary),
                        word,
                    ))))
                },
            )
            .with_subtitle("Definitions, synonyms and spelling")
            .with_icon(glyph())
            .with_keywords(&[
                "dictionary",
                "definition",
                "meaning",
                "thesaurus",
                "synonym",
                "spell",
                "look up",
            ])
            .with_argument(ArgumentSpec::text("word", "Word"))
        };
        Self {
            dictionary: Arc::clone(dictionary),
            commands: CommandsProvider::new(PROVIDER, SectionKind::Commands, vec![define]),
        }
    }

    fn answer_for(&self, word: &str) -> Option<Item> {
        // An answer shows only a known word, so it never needs spelling suggestions.
        let (title, subtitle) = match self.dictionary.find(word, 0) {
            Lookup::System { word, text } => (first_sense(&text), word),
            Lookup::WordNet(definition) => {
                let first = definition.meanings.first()?;
                (
                    shorten(without_domain(&first.definition)),
                    format!("{} · {}", definition.word, first.pos.name()),
                )
            }
            // Without a dictionary the answer leads to the download, once asked for.
            Lookup::NoDictionary { word } => {
                let mut item = Item::new(ItemId::from(ANSWER_ID), "Download Dictionary")
                    .with_subtitle(word.clone())
                    .with_kind(ItemKind::Answer)
                    .with_icon(glyph())
                    .with_action(Action::new(SHOW, "Set Up Dictionary").with_shortcut("Enter"));
                // The card names what kind of answer this is, like a found definition.
                item.accessories.push(Accessory::Tag {
                    text: "Definition".into(),
                });
                item.payload = Some(word.into());
                return Some(item);
            }
            Lookup::NotFound { .. } => return None,
        };
        let mut item = Item::new(ItemId::from(ANSWER_ID), title)
            .with_subtitle(subtitle)
            .with_kind(ItemKind::Answer)
            .with_icon(glyph())
            .with_action(Action::new(SHOW, "Show Definition").with_shortcut("Enter"))
            .with_action(Action::new(COPY, "Copy Definition").with_shortcut("mod+Enter"));
        item.accessories.push(Accessory::Tag {
            text: "Definition".into(),
        });
        item.payload = Some(word.into());
        Some(item)
    }
}

impl Provider for DictionaryProvider {
    fn id(&self) -> &str {
        PROVIDER
    }

    fn section(&self) -> SectionKind {
        SectionKind::Commands
    }

    fn items(&self) -> Arc<[Item]> {
        self.commands.items()
    }

    fn answer(&self, query: &str) -> Option<Item> {
        let word = word_of_query(query)?;
        let mut state = lock(&self.dictionary.state);
        if let Some((cached, item)) = &state.answer
            && cached == word
        {
            return item.clone();
        }
        drop(state);
        let item = self.answer_for(word);
        state = lock(&self.dictionary.state);
        state.answer = Some((word.to_owned(), item.clone()));
        item
    }

    fn perform(
        &self,
        item: &Item,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        if item.id.as_str() != ANSWER_ID {
            return self.commands.perform(item, action_id, context);
        }
        let word = item
            .payload
            .as_deref()
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
        match action_id {
            SHOW => Ok(Outcome::Push(Box::new(DefinitionView::new(
                Arc::clone(&self.dictionary),
                word,
            )))),
            COPY => Ok(ActionOutcome::CopyText {
                text: view::plain_text(&self.dictionary.lookup(word)),
            }
            .into()),
            other => Err(ActionError::Unsupported {
                item: item.id.to_string(),
                action: other.into(),
            }),
        }
    }
}
