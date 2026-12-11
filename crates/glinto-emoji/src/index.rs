//! The search index over the embedded data.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::sync::OnceLock;

use nucleo_matcher::pattern::{Atom, AtomKind, CaseMatching, Normalization};
use nucleo_matcher::{Config, Matcher, Utf32Str, Utf32String};

use crate::data::{self, Data};
use crate::emoji::{Emoji, Group};
use crate::fold::{char_mask, fold, glyph_key};

/// Queries longer than this (in bytes, after trimming) match nothing: no name with its
/// keywords is that long, and it bounds the work a pasted block of text can cause.
pub const MAX_QUERY_LEN: usize = 256;

/// Fuzzy matching applies to query words of at least this many characters; shorter words
/// would match nearly everything.
const MIN_FUZZY_WORD_CHARS: usize = 2;

/// Queries with more words skip fuzzy matching.
const MAX_FUZZY_WORDS: usize = 6;

/// A fuzzy match of a query word must score at least this share of the word's score
/// against itself, which drops matches whose characters are scattered.
const MIN_FUZZY_SHARE: (u32, u32) = (2, 3);

/// The longest glyph lookup worth trying; the longest emoji sequence has 10 code points.
const MAX_GLYPH_LEN: usize = 64;

thread_local! {
    /// The fuzzy matcher keeps scratch buffers, so each thread reuses one.
    static MATCHER: RefCell<Matcher> = RefCell::new(Matcher::new(Config::DEFAULT));
}

/// How a result matched the query. Variants are ordered best first, and results are ranked
/// by this before anything else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize),
    serde(rename_all = "camelCase")
)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum MatchKind {
    /// The query is the emoji or symbol itself, or one of its skin tone variants.
    Glyph,
    /// The query is the name ("thumbs up", "flag germany").
    Name,
    /// The name starts with the query ("thumbs" finds "thumbs up" and "thumbs down").
    NamePrefix,
    /// The query is one of the keywords ("+1" finds 👍).
    Keyword,
    /// Every word of the query starts a word of the name, in any order ("germany" finds
    /// "flag: Germany", "tech wom" finds "woman technologist").
    NameWords,
    /// Every word of the query starts a word of the name or keywords, at least one of them
    /// from the keywords ("thum" finds 👍 through the keyword "thumb").
    KeywordPrefix,
    /// Every word of the query (of two or more characters) matches a word of the name or
    /// keywords fuzzily, as a close subsequence of its characters ("thmbs" finds "thumbs up",
    /// "wmn tech" finds "woman technologist"). Only tried while the better kinds leave room
    /// below the limit.
    Fuzzy,
}

/// One search result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize),
    serde(rename_all = "camelCase")
)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Match<'a> {
    /// The emoji or symbol.
    pub emoji: &'a Emoji,
    /// The sequence the query matched: the emoji's default glyph, or the skin tone variant
    /// that was pasted as the query.
    pub glyph: &'static str,
    /// How it matched.
    pub kind: MatchKind,
    /// The keyword that matched, for [`MatchKind::Keyword`] and [`MatchKind::KeywordPrefix`].
    pub keyword: Option<&'static str>,
}

/// An emoji's text, folded once when the index is built.
struct Prepared {
    /// Folded name.
    name: Box<str>,
    /// Number of words in `name`, the tie-breaker for word and prefix matches (fewer words
    /// leave less unmatched).
    name_words: u32,
    /// Folded keywords, in the order of [`Emoji::keywords`].
    keywords: Box<[Box<str>]>,
    /// The distinct words of the name, then of the keywords in order.
    words: Box<[Word]>,
    /// [`char_mask`] of name and keywords together.
    mask: u64,
}

impl Prepared {
    fn new(emoji: &Emoji) -> Self {
        let name = fold(emoji.name());
        let keywords: Box<[Box<str>]> = emoji
            .keywords()
            .iter()
            .map(|keyword| fold(keyword).into_boxed_str())
            .collect();
        let mut words: Vec<Word> = Vec::new();
        let name_words = name.split(' ').map(|word| (word, None));
        let keyword_words = keywords
            .iter()
            .enumerate()
            .filter_map(|(k, keyword)| Some((u16::try_from(k).ok()?, keyword)))
            .flat_map(|(k, keyword)| keyword.split(' ').map(move |word| (word, Some(k))));
        for (word, keyword) in name_words.chain(keyword_words) {
            if !word.is_empty() && !words.iter().any(|w| *w.text == *word) {
                words.push(Word {
                    text: word.into(),
                    mask: char_mask(word),
                    keyword,
                });
            }
        }
        Self {
            name_words: u32::try_from(name.split(' ').count()).unwrap_or(u32::MAX),
            mask: words.iter().fold(0, |mask, word| mask | word.mask),
            words: words.into_boxed_slice(),
            name: name.into_boxed_str(),
            keywords,
        }
    }

    /// The best non-fuzzy way `query` (folded, with its `words`) matches, with the rank
    /// within that kind (lower is better) and the index of the matching keyword.
    fn classify(&self, query: &str, words: &[&str]) -> Option<(MatchKind, u32, Option<usize>)> {
        if *self.name == *query {
            return Some((MatchKind::Name, 0, None));
        }
        if let Some(rest) = self.name.strip_prefix(query) {
            // Prefixes that end at a word boundary ("sun" in "sun with face") before those
            // that end inside a word ("sun" in "sunset").
            let partial = if rest.starts_with(' ') { 0 } else { 1 << 16 };
            return Some((MatchKind::NamePrefix, partial | self.name_words, None));
        }
        if let Some(k) = self.keywords.iter().position(|k| **k == *query) {
            return Some((MatchKind::Keyword, 0, Some(k)));
        }
        // Name words come first, so a word found in the name is not credited to a keyword.
        let mut keyword = None;
        for query_word in words {
            let word = self.words.iter().find(|w| w.text.starts_with(query_word))?;
            if let Some(k) = word.keyword {
                keyword.get_or_insert(usize::from(k));
            }
        }
        Some(match keyword {
            None => (MatchKind::NameWords, self.name_words, None),
            Some(k) => (MatchKind::KeywordPrefix, self.name_words, Some(k)),
        })
    }
}

/// A word of an emoji's folded name or keywords.
///
/// The fuzzy matcher also works word by word: a fuzzy query word must match within one
/// word, so its characters cannot be gathered from all over the name and keywords.
struct Word {
    text: Box<str>,
    /// [`char_mask`] of `text`.
    mask: u64,
    /// The keyword it comes from, `None` for words of the name.
    keyword: Option<u16>,
}

/// A match before ranking.
struct Hit {
    kind: MatchKind,
    rank: u32,
    index: usize,
    glyph: &'static str,
    keyword: Option<usize>,
}

impl Hit {
    /// Kind, then rank within the kind, then data order (CLDR order for emoji, which puts
    /// common emoji first; text symbols after emoji). Unique, so ranking is deterministic.
    fn key(&self) -> (MatchKind, u32, usize) {
        (self.kind, self.rank, self.index)
    }
}

/// Every emoji and text symbol, prepared for search and browsing.
///
/// Use [`EmojiIndex::global`]; building an index takes a few milliseconds and the data never
/// changes at run time. The index is immutable, `Send + Sync`, and searches may run in
/// parallel.
pub struct EmojiIndex {
    data: Data,
    prepared: Box<[Prepared]>,
    /// [`glyph_key`] of every glyph and skin tone variant → record index and sequence.
    glyphs: HashMap<String, (usize, &'static str)>,
}

impl fmt::Debug for EmojiIndex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EmojiIndex")
            .field("len", &self.data.emoji.len())
            .field("emoji_version", &self.data.emoji_version)
            .field("cldr_version", &self.data.cldr_version)
            .finish_non_exhaustive()
    }
}

impl Default for EmojiIndex {
    fn default() -> Self {
        Self::new()
    }
}

impl EmojiIndex {
    /// The shared index, built on first use.
    pub fn global() -> &'static Self {
        static INDEX: OnceLock<EmojiIndex> = OnceLock::new();
        INDEX.get_or_init(Self::new)
    }

    /// Builds a new index from the embedded data. Prefer [`EmojiIndex::global`].
    pub fn new() -> Self {
        let data = data::decode();
        let prepared = data.emoji.iter().map(Prepared::new).collect();
        let mut glyphs = HashMap::with_capacity(data.emoji.len() * 3);
        for (index, emoji) in data.emoji.iter().enumerate() {
            for sequence in emoji.sequences() {
                glyphs
                    .entry(glyph_key(sequence))
                    .or_insert((index, sequence));
            }
        }
        Self {
            data,
            prepared,
            glyphs,
        }
    }

    /// Number of emoji and symbols (skin tone variants not counted).
    pub fn len(&self) -> usize {
        self.data.emoji.len()
    }

    /// Always false; the index has the embedded data.
    pub fn is_empty(&self) -> bool {
        self.data.emoji.is_empty()
    }

    /// Every emoji in CLDR order, then every text symbol.
    pub fn all(&self) -> &[Emoji] {
        &self.data.emoji
    }

    /// Every group in display order with its emoji, for browsing without a query.
    pub fn by_group(&self) -> impl ExactSizeIterator<Item = (Group, &[Emoji])> {
        self.data
            .groups
            .iter()
            .map(|(group, range)| (*group, &self.data.emoji[range.clone()]))
    }

    /// The emoji of one group, in display order.
    pub fn group(&self, group: Group) -> &[Emoji] {
        self.by_group()
            .find_map(|(g, emoji)| (g == group).then_some(emoji))
            .unwrap_or_default()
    }

    /// The emoji or symbol of a glyph or any of its skin tone variants, with or without
    /// presentation selectors ("❤", "❤️" and "👍🏽" all work).
    pub fn get(&self, glyph: &str) -> Option<&Emoji> {
        self.lookup(glyph).map(|(index, _)| &self.data.emoji[index])
    }

    /// The Unicode emoji version of the data ("18.0").
    pub fn emoji_version(&self) -> &'static str {
        self.data.emoji_version
    }

    /// The CLDR version of the names and keywords ("49.0.0").
    pub fn cldr_version(&self) -> &'static str {
        self.data.cldr_version
    }

    /// Searches names, keywords and glyphs; returns at most `limit` results, best first.
    ///
    /// Matching ignores case, accents, punctuation and Unicode normalisation differences.
    /// Results are ranked by [`MatchKind`], then within a kind (shorter names first for
    /// prefix matches, higher scores for fuzzy matches), then in CLDR order. The same query
    /// always gives the same results. An empty or blank query gives no results; browse with
    /// [`EmojiIndex::by_group`] instead.
    pub fn search(&self, query: &str, limit: usize) -> Vec<Match<'_>> {
        self.search_filtered(query, limit, |_| true)
    }

    /// Like [`EmojiIndex::search`], but only considers emoji for which `filter` returns true,
    /// for example to leave out emoji newer than the system's emoji font:
    ///
    /// ```
    /// use glinto_emoji::{EmojiIndex, EmojiVersion};
    ///
    /// let supported = EmojiVersion::new(15, 0);
    /// let results = EmojiIndex::global().search_filtered("face", 20, |emoji| {
    ///     emoji.version().is_none_or(|version| version <= supported)
    /// });
    /// assert!(results.iter().all(|m| m.emoji.version() <= Some(supported)));
    /// ```
    pub fn search_filtered(
        &self,
        query: &str,
        limit: usize,
        mut filter: impl FnMut(&Emoji) -> bool,
    ) -> Vec<Match<'_>> {
        let query = query.trim();
        if query.is_empty() || limit == 0 || query.len() > MAX_QUERY_LEN {
            return Vec::new();
        }
        let emoji = &self.data.emoji;
        let mut hits = Vec::new();
        let glyph_match = self.lookup(query);
        if let Some((index, glyph)) = glyph_match
            && filter(&emoji[index])
        {
            hits.push(Hit {
                kind: MatchKind::Glyph,
                rank: 0,
                index,
                glyph,
                keyword: None,
            });
        }

        let folded = fold(query);
        if !folded.is_empty() {
            let words: Vec<&str> = folded.split(' ').collect();
            let mask = char_mask(&folded);
            // Records already ranked (or rejected by the filter), so the fuzzy pass skips them.
            let mut seen = vec![false; emoji.len()];
            if let Some((index, _)) = glyph_match {
                seen[index] = true;
            }
            for (index, prepared) in self.prepared.iter().enumerate() {
                if seen[index] || mask & !prepared.mask != 0 {
                    continue;
                }
                let Some((kind, rank, keyword)) = prepared.classify(&folded, &words) else {
                    continue;
                };
                seen[index] = true;
                if filter(&emoji[index]) {
                    hits.push(Hit {
                        kind,
                        rank,
                        index,
                        glyph: emoji[index].glyph,
                        keyword,
                    });
                }
            }
            if hits.len() < limit && words.len() <= MAX_FUZZY_WORDS {
                self.fuzzy(&words, mask, &seen, &mut filter, &mut hits);
            }
        }

        if hits.len() > limit {
            hits.select_nth_unstable_by_key(limit - 1, Hit::key);
            hits.truncate(limit);
        }
        hits.sort_unstable_by_key(Hit::key);
        hits.into_iter()
            .map(|hit| {
                let emoji = &emoji[hit.index];
                Match {
                    emoji,
                    glyph: hit.glyph,
                    kind: hit.kind,
                    keyword: hit.keyword.map(|k| emoji.keywords[k]),
                }
            })
            .collect()
    }

    /// Adds fuzzy matches of every record not yet in `seen`. Each query word must match a
    /// word of the record; the rank is the sum of the best score per query word, doubled,
    /// plus one for each that matched in the name, so name matches win ties.
    fn fuzzy(
        &self,
        words: &[&str],
        mask: u64,
        seen: &[bool],
        filter: &mut impl FnMut(&Emoji) -> bool,
        hits: &mut Vec<Hit>,
    ) {
        if words
            .iter()
            .all(|word| word.chars().count() < MIN_FUZZY_WORD_CHARS)
        {
            return;
        }
        MATCHER.with_borrow_mut(|matcher| {
            // Conversion buffer for words that are not ASCII.
            let mut chars = Vec::new();
            // Each word with its mask and the lowest score that counts. Words too short to
            // match fuzzily must still be in the text, which the record mask checks.
            let atoms: Vec<(Atom, u64, u16)> = words
                .iter()
                .filter(|word| word.chars().count() >= MIN_FUZZY_WORD_CHARS)
                .map(|word| {
                    let atom = Atom::new(
                        word,
                        CaseMatching::Respect,
                        Normalization::Never,
                        AtomKind::Fuzzy,
                        false,
                    );
                    let own = atom
                        .score(Utf32String::from(*word).slice(..), matcher)
                        .map_or(0, u32::from);
                    let min = own * MIN_FUZZY_SHARE.0 / MIN_FUZZY_SHARE.1;
                    (
                        atom,
                        char_mask(word),
                        u16::try_from(min).unwrap_or(u16::MAX),
                    )
                })
                .collect();
            for (index, prepared) in self.prepared.iter().enumerate() {
                if seen[index] || mask & !prepared.mask != 0 {
                    continue;
                }
                let total = atoms
                    .iter()
                    .try_fold(0u32, |total, (atom, atom_mask, min)| {
                        let best = prepared
                            .words
                            .iter()
                            .filter(|word| atom_mask & !word.mask == 0)
                            .filter_map(|word| {
                                let text = Utf32Str::new(&word.text, &mut chars);
                                let score = atom.score(text, matcher)?;
                                let in_name = u32::from(word.keyword.is_none());
                                (score >= *min).then_some(u32::from(score) * 2 + in_name)
                            })
                            .max()?;
                        Some(total + best)
                    });
                let Some(total) = total else {
                    continue;
                };
                let emoji = &self.data.emoji[index];
                if filter(emoji) {
                    hits.push(Hit {
                        kind: MatchKind::Fuzzy,
                        rank: u32::MAX - total,
                        index,
                        glyph: emoji.glyph,
                        keyword: None,
                    });
                }
            }
        });
    }

    fn lookup(&self, text: &str) -> Option<(usize, &'static str)> {
        let text = text.trim();
        if text.is_empty() || text.len() > MAX_GLYPH_LEN {
            return None;
        }
        self.glyphs.get(&glyph_key(text)).copied()
    }
}
