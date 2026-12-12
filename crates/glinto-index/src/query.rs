//! Matching queries against the tree.
//!
//! A query is split into words, folded like names. A file matches when every word occurs in its
//! name or in the name of a folder above it (below its root), and at least one word occurs in
//! its own name: "invoice 2026" finds `2026/Invoice.pdf` and `Invoices/2026-03.pdf`, but not
//! every file in a folder named "Invoices".
//!
//! Each word is found with one SIMD substring scan over the whole text buffer, which yields the
//! nodes whose names contain it as a bit set. Candidates are the nodes with at least one bit;
//! the words their names lack are looked up in their ancestors. Matches are scored (see
//! [`score_word`]) and the best are kept in a bounded heap, so memory does not grow with the
//! number of matches.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::ops::Range;

use glinto_platform::files::FileKind;
use memchr::memmem;

use crate::text::fold;
use crate::tree::{NONE, Tree, flags, id_of};

/// Most words a query may have; more are ignored.
const MAX_WORDS: usize = 8;

/// How well a word matched a name.
mod points {
    /// The name is the word.
    pub(super) const EXACT: i64 = 1000;
    /// The name without its extension is the word.
    pub(super) const STEM: i64 = 900;
    /// The name starts with the word.
    pub(super) const PREFIX: i64 = 600;
    /// The word starts a word of the name.
    pub(super) const WORD: i64 = 400;
    /// The word is inside the name.
    pub(super) const INSIDE: i64 = 200;
    /// The word is in a folder above.
    pub(super) const FOLDER: i64 = 60;
    /// Taken off per folder level below the root.
    pub(super) const DEPTH: i64 = 8;
    /// Taken off per byte of the name, so shorter names come first.
    pub(super) const LENGTH: i64 = 1;
}

/// A parsed query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    words: Vec<String>,
    kinds: u16,
}

impl Query {
    /// Parses `text` into folded words. Path separators separate words too.
    pub fn new(text: &str) -> Self {
        let mut words: Vec<String> = Vec::new();
        for word in text
            .split(|c: char| c.is_whitespace() || c == '/' || c == '\\')
            .filter(|word| !word.is_empty())
        {
            let word = fold(word).into_owned();
            if !word.is_empty() && !words.contains(&word) && words.len() < MAX_WORDS {
                words.push(word);
            }
        }
        // Longer words first: they are rarer, so their scans narrow the candidates most.
        words.sort_by_key(|word| Reverse(word.len()));
        Self { words, kinds: 0 }
    }

    /// Only finds files of these kinds; an empty list finds every kind.
    #[must_use]
    pub fn with_kinds(mut self, kinds: &[FileKind]) -> Self {
        self.kinds = kinds
            .iter()
            .fold(0, |mask, kind| mask | (1 << kind.index()));
        self
    }

    /// Whether the query has no words; it then matches nothing.
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// The folded words, longest first.
    pub fn words(&self) -> &[String] {
        &self.words
    }

    fn accepts(&self, kind: u8) -> bool {
        self.kinds == 0 || self.kinds & (1 << kind) != 0
    }
}

/// A match: the node and its score.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Hit {
    pub(crate) node: u32,
    pub(crate) score: i64,
}

impl Ord for Hit {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        // Better first: higher score, then the older node (crawled earlier, usually shallower).
        other
            .score
            .cmp(&self.score)
            .then_with(|| self.node.cmp(&other.node))
    }
}

impl PartialOrd for Hit {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// The best `limit` matches, best first, and how many nodes matched in all.
pub(crate) fn search(tree: &Tree, query: &Query, limit: usize) -> (Vec<Hit>, usize) {
    if query.is_empty() || limit == 0 || tree.nodes.is_empty() {
        return (Vec::new(), 0);
    }
    let finders: Vec<memmem::Finder<'_>> = query
        .words
        .iter()
        .map(|word| memmem::Finder::new(word.as_bytes()))
        .collect();
    let sets: Vec<Vec<u64>> = finders.iter().map(|f| name_hits(tree, f)).collect();
    let all = (1u32 << sets.len()) - 1;

    // A max-heap of the worst kept hit on top, to drop it when a better one comes.
    let mut best: BinaryHeap<Hit> = BinaryHeap::with_capacity(limit + 1);
    let mut total = 0;
    let blocks = sets.first().map_or(0, Vec::len);
    for block in 0..blocks {
        let mut any = sets.iter().fold(0u64, |acc, set| acc | set[block]);
        while any != 0 {
            let bit = any.trailing_zeros();
            any &= any - 1;
            let id = id_of(block * 64 + bit as usize);
            let node = tree.node(id);
            if !node.is_searchable() || !query.accepts(node.kind) {
                continue;
            }
            let mut own = 0u32;
            for (word, set) in sets.iter().enumerate() {
                if set[block] & (1 << bit) != 0 {
                    own |= 1 << word;
                }
            }
            let Some(folder_words) = find_in_folders(tree, node.parent, &sets, all & !own) else {
                continue;
            };
            total += 1;
            let score = score(tree, id, query, &finders, own, folder_words);
            let hit = Hit { node: id, score };
            if best.len() < limit {
                best.push(hit);
            } else if best.peek().is_some_and(|worst| hit < *worst) {
                best.pop();
                best.push(hit);
            }
        }
    }
    (best.into_sorted_vec(), total)
}

/// One bit per node: whether the node's text (folded or original name) contains the word.
fn name_hits(tree: &Tree, finder: &memmem::Finder<'_>) -> Vec<u64> {
    let mut set = vec![0u64; tree.nodes.len().div_ceil(64)];
    let mut node = 0usize;
    for offset in finder.find_iter(&tree.text) {
        // Advance to the node whose text holds the offset; offsets and nodes ascend together.
        while node + 1 < tree.nodes.len() && tree.nodes[node + 1].text as usize <= offset {
            node += 1;
        }
        set[node / 64] |= 1 << (node % 64);
    }
    set
}

/// Looks for the words in `missing` (bits into `sets`) in the names of `folder` and the
/// folders above it, roots excluded. The words found, or `None` if any is missing.
fn find_in_folders(tree: &Tree, folder: u32, sets: &[Vec<u64>], missing: u32) -> Option<u32> {
    if missing == 0 {
        return Some(0);
    }
    let mut found = 0u32;
    let mut current = folder;
    while current != NONE && found != missing {
        let node = tree.node(current);
        if node.is(flags::ROOT) {
            break;
        }
        let (block, bit) = (current as usize / 64, current % 64);
        for (word, set) in sets.iter().enumerate() {
            if missing & (1 << word) != 0 && set[block] & (1 << bit) != 0 {
                found |= 1 << word;
            }
        }
        current = node.parent;
    }
    (found == missing).then_some(found)
}

fn score(
    tree: &Tree,
    id: u32,
    query: &Query,
    finders: &[memmem::Finder<'_>],
    own: u32,
    folder_words: u32,
) -> i64 {
    let name = tree.folded(id);
    let mut score = 0;
    for (word, finder) in finders.iter().enumerate() {
        if own & (1 << word) != 0 {
            score += score_word(name, query.words[word].as_bytes(), finder);
        } else if folder_words & (1 << word) != 0 {
            score += points::FOLDER;
        }
    }
    let depth = i64::from(tree.depth(id));
    let length = i64::try_from(name.len()).unwrap_or(i64::MAX);
    score - depth * points::DEPTH - length * points::LENGTH
}

/// Points for the best place of `word` in the folded `name`.
fn score_word(name: &[u8], word: &[u8], finder: &memmem::Finder<'_>) -> i64 {
    if name == word {
        return points::EXACT;
    }
    if stem(name) == word {
        return points::STEM;
    }
    if name.starts_with(word) {
        return points::PREFIX;
    }
    let mut best = None;
    for at in finder.find_iter(name) {
        if starts_word(name, at) {
            return points::WORD;
        }
        best = Some(points::INSIDE);
    }
    // Only the original name (in its own case) contained the word.
    best.unwrap_or(points::INSIDE / 2)
}

/// The name without its last extension; names starting with a dot keep it.
fn stem(name: &[u8]) -> &[u8] {
    match memchr::memrchr(b'.', name) {
        Some(dot) if dot > 0 => &name[..dot],
        _ => name,
    }
}

/// Whether a word of the name starts at byte `at`: after a separator or a digit/letter change.
fn starts_word(name: &[u8], at: usize) -> bool {
    let Some(&before) = at.checked_sub(1).and_then(|i| name.get(i)) else {
        return true;
    };
    let current = name[at];
    !before.is_ascii_alphanumeric() && before < 0x80
        || before.is_ascii_digit() != current.is_ascii_digit()
}

/// Character ranges of the original name that the words matched, for highlighting. Only for
/// ASCII names, where folding keeps every character in place.
pub(crate) fn match_ranges(tree: &Tree, id: u32, query: &Query) -> Vec<Range<u32>> {
    let name = tree.name(id);
    if !name.is_ascii() {
        return Vec::new();
    }
    let folded = tree.folded(id);
    let mut ranges: Vec<Range<u32>> = query
        .words
        .iter()
        .filter_map(|word| {
            let at = memmem::find(folded, word.as_bytes())?;
            let start = u32::try_from(at).ok()?;
            let end = u32::try_from(at + word.len()).ok()?;
            Some(start..end)
        })
        .collect();
    ranges.sort_by_key(|range| range.start);
    let mut merged: Vec<Range<u32>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match merged.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn tree() -> Tree {
        let mut tree = Tree::default();
        let root = tree.add_root(Path::new("/home/invoices")).expect("root");
        let invoices = tree.add(root, b"Invoices", true).expect("folder");
        let year = tree.add(invoices, b"2026", true).expect("year");
        tree.add(year, b"march.pdf", false);
        tree.add(year, b"Invoice.pdf", false);
        tree.add(root, b"invoice", false);
        tree.add(root, b"my-invoice-draft.txt", false);
        tree.add(root, b"reinvoiced.txt", false);
        tree
    }

    fn names(tree: &Tree, query: &Query) -> Vec<String> {
        search(tree, query, 10)
            .0
            .iter()
            .map(|hit| String::from_utf8_lossy(tree.name(hit.node)).into_owned())
            .collect()
    }

    #[test]
    fn ranks_exact_prefix_word_and_inner_matches() {
        let tree = tree();
        assert_eq!(
            names(&tree, &Query::new("invoice")),
            [
                "invoice",
                "Invoice.pdf",
                "Invoices",
                "my-invoice-draft.txt",
                "reinvoiced.txt"
            ]
        );
    }

    #[test]
    fn words_may_match_folders_above_but_not_the_root() {
        let tree = tree();
        assert_eq!(
            names(&tree, &Query::new("2026 march")),
            ["march.pdf"],
            "march in the name, 2026 in its folder"
        );
        assert_eq!(
            names(&tree, &Query::new("invoices/2026 pdf")),
            ["march.pdf", "Invoice.pdf"]
        );
        // The root's path contains "home", but roots are never matched.
        assert!(names(&tree, &Query::new("home")).is_empty());
        // A folder's name alone does not make every file in it match.
        assert_eq!(names(&tree, &Query::new("2026")), ["2026"]);
    }

    #[test]
    fn filters_by_kind_and_counts_all_matches() {
        let tree = tree();
        let query = Query::new("invoice").with_kinds(&[FileKind::Folder]);
        assert_eq!(names(&tree, &query), ["Invoices"]);
        let (hits, total) = search(&tree, &Query::new("i"), 2);
        assert_eq!(hits.len(), 2);
        assert_eq!(total, 5);
    }

    #[test]
    fn deleted_nodes_do_not_match() {
        let mut tree = tree();
        let id = tree
            .lookup(Path::new("/home/invoices/invoice"))
            .expect("file");
        tree.remove(id);
        assert!(!names(&tree, &Query::new("invoice")).contains(&"invoice".to_owned()));
    }

    #[test]
    fn queries_fold_and_split() {
        let query = Query::new("  Résumé  docs/2026 docs ");
        assert_eq!(query.words(), ["resume", "docs", "2026"]);
        assert!(Query::new(" / ").is_empty());
    }

    #[test]
    fn highlights_ascii_names() {
        let tree = tree();
        let id = tree
            .lookup(Path::new("/home/invoices/my-invoice-draft.txt"))
            .expect("file");
        assert_eq!(
            match_ranges(&tree, id, &Query::new("draft invoice")),
            [3..10, 11..16]
        );
        let overlapping = match_ranges(&tree, id, &Query::new("voi inv"));
        assert_eq!((overlapping.len(), overlapping.first()), (1, Some(&(3..8))));
    }

    #[test]
    fn word_starts() {
        assert!(starts_word(b"my-file", 3));
        assert!(starts_word(b"file2026", 4));
        assert!(!starts_word(b"profile", 3));
        assert!(starts_word(b"file", 0));
    }
}
