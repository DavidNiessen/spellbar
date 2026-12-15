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
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use memchr::memmem;
use spellbar_platform::files::FileKind;

use crate::operators::{self, DateSpec, Parsed};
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
    /// Taken off per byte of the name in a query of filters alone, so shorter names come
    /// first among those looked at on disk.
    pub(super) const LENGTH: i64 = 1;
}

/// A parsed query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    words: Vec<String>,
    kinds: u16,
    filters: Filters,
}

/// What search operators (FILE-7) ask for besides words, resolved to what nodes are checked
/// against.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Filters {
    excluded_kinds: u16,
    /// Folded, without the dot.
    extensions: Vec<String>,
    excluded_extensions: Vec<String>,
    /// Folded words and phrases the name must not contain.
    excluded: Vec<String>,
    folders: Vec<Folder>,
    excluded_folders: Vec<Folder>,
    /// Last changed in this span; ends included, open ends unbounded.
    pub(crate) modified: Option<(Option<SystemTime>, Option<SystemTime>)>,
    /// Size in bytes.
    pub(crate) size: Option<operators::Range>,
}

/// An `in:` folder.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Folder {
    /// A folder whose folded name contains this.
    Name(String),
    /// Below this path.
    Path(PathBuf),
}

impl Filters {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Whether the node passes the filters that the tree can answer.
    fn accepts(&self, tree: &Tree, id: u32, folders: &[Option<u32>]) -> bool {
        let node = tree.node(id);
        if self.excluded_kinds & (1 << node.kind) != 0 {
            return false;
        }
        let name = tree.folded(id);
        if !self.extensions.is_empty()
            && (node.is(flags::DIR) || !self.extensions.iter().any(|ext| has_extension(name, ext)))
        {
            return false;
        }
        if self
            .excluded_extensions
            .iter()
            .any(|ext| has_extension(name, ext))
        {
            return false;
        }
        if self
            .excluded
            .iter()
            .any(|word| memmem::find(name, word.as_bytes()).is_some())
        {
            return false;
        }
        let (wanted, unwanted) = folders.split_at(self.folders.len());
        self.folders
            .iter()
            .zip(wanted)
            .all(|(folder, node)| in_folder(tree, id, folder, *node))
            && !self
                .excluded_folders
                .iter()
                .zip(unwanted)
                .any(|(folder, node)| in_folder(tree, id, folder, *node))
    }

    /// Whether files must be looked at on disk: their time or size is asked for.
    pub(crate) fn needs_metadata(&self) -> bool {
        self.modified.is_some() || self.size.is_some()
    }

    /// Whether a file's time and size pass.
    pub(crate) fn accepts_metadata(&self, modified: Option<SystemTime>, size: u64) -> bool {
        if let Some((from, to)) = self.modified {
            let Some(modified) = modified else {
                return false;
            };
            if from.is_some_and(|from| modified < from) || to.is_some_and(|to| modified > to) {
                return false;
            }
        }
        self.size.is_none_or(|range| range.contains(size))
    }
}

/// Whether the folded name ends with `.ext`.
fn has_extension(name: &[u8], ext: &str) -> bool {
    name.len() > ext.len()
        && name.ends_with(ext.as_bytes())
        && name[name.len() - ext.len() - 1] == b'.'
}

/// Whether node `id` is below `folder`; `node` is the folder's node when the index has it.
fn in_folder(tree: &Tree, id: u32, folder: &Folder, node: Option<u32>) -> bool {
    match (folder, node) {
        (Folder::Path(_), Some(target)) => {
            let mut current = tree.node(id).parent;
            while current != NONE {
                if current == target {
                    return true;
                }
                current = tree.node(current).parent;
            }
            false
        }
        (Folder::Path(path), None) => tree.path(id).starts_with(path),
        (Folder::Name(name), _) => {
            let mut current = tree.node(id).parent;
            while current != NONE {
                let node = tree.node(current);
                let found = if node.is(flags::ROOT) {
                    // A root's name is its whole path: compare its last component.
                    let path = tree.path(current);
                    path.file_name()
                        .is_some_and(|last| fold(&last.to_string_lossy()).contains(name.as_str()))
                } else {
                    memmem::find(tree.folded(current), name.as_bytes()).is_some()
                };
                if found {
                    return true;
                }
                current = node.parent;
            }
            false
        }
    }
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
        Self {
            words,
            kinds: 0,
            filters: Filters::default(),
        }
    }

    /// Parses `text` with search operators (FILE-7, see [`operators`]): `kind:`, `ext:`,
    /// `in:`, `modified:`, `size:`, quoted phrases and `-exclusions`. Times are relative to
    /// now in the system's time zone.
    pub fn with_operators(text: &str) -> Self {
        Self::from_parsed(
            &operators::parse(text),
            &jiff::ZonedDateTime::now(),
            std::env::home_dir().as_deref(),
        )
    }

    /// The query for parsed operators, with times relative to `now` and `~` meaning `home`.
    pub fn from_parsed(parsed: &Parsed, now: &jiff::ZonedDateTime, home: Option<&Path>) -> Self {
        let mut query = Self::new(&parsed.words.join(" "));
        for phrase in &parsed.phrases {
            let phrase = fold(phrase.trim()).into_owned();
            if !phrase.is_empty() && !query.words.contains(&phrase) && query.words.len() < MAX_WORDS
            {
                query.words.push(phrase);
            }
        }
        query.words.sort_by_key(|word| Reverse(word.len()));
        let query = query.with_kinds(&parsed.kinds);
        let folded = |values: &[String]| -> Vec<String> {
            values
                .iter()
                .map(|value| fold(value).into_owned())
                .filter(|value| !value.is_empty())
                .collect()
        };
        let to_folder = |value: &String| -> Folder {
            let expanded = match (value.strip_prefix('~'), home) {
                (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
                    Some(home.join(rest.trim_start_matches(['/', '\\'])))
                }
                _ => None,
            };
            match expanded {
                Some(path) => Folder::Path(path),
                None if Path::new(value).is_absolute() => Folder::Path(PathBuf::from(value)),
                None => Folder::Name(fold(value.trim_matches(['/', '\\'])).into_owned()),
            }
        };
        let filters = Filters {
            excluded_kinds: mask(&parsed.excluded_kinds),
            extensions: folded(&parsed.extensions),
            excluded_extensions: folded(&parsed.excluded_extensions),
            excluded: folded(&parsed.excluded),
            folders: parsed.folders.iter().map(to_folder).collect(),
            excluded_folders: parsed.excluded_folders.iter().map(to_folder).collect(),
            modified: parsed.modified.map(|spec| time_span(spec, now)),
            size: parsed.size,
        };
        Self { filters, ..query }
    }

    /// Only finds files of these kinds; an empty list finds every kind.
    #[must_use]
    pub fn with_kinds(mut self, kinds: &[FileKind]) -> Self {
        self.kinds = mask(kinds);
        self
    }

    /// Whether the query has neither words nor filters; it then matches nothing. A query of
    /// filters alone (`kind:pdf modified:today`) matches every file that passes them.
    pub fn is_empty(&self) -> bool {
        self.words.is_empty() && self.kinds == 0 && self.filters.is_empty()
    }

    /// Whether the query has no words, only filters: its matches are best listed newest
    /// first.
    pub fn has_words(&self) -> bool {
        !self.words.is_empty()
    }

    pub(crate) fn filters(&self) -> &Filters {
        &self.filters
    }

    /// The folded words, longest first.
    pub fn words(&self) -> &[String] {
        &self.words
    }

    fn accepts(&self, kind: u8) -> bool {
        self.kinds == 0 || self.kinds & (1 << kind) != 0
    }

    /// Whether a file found elsewhere (the system's index of contents, FILE-6) passes the
    /// filters on its name and folders: kinds, extensions, exclusions and `in:`. The words are
    /// not checked; [`accepts_metadata`](Self::accepts_metadata) checks time and size.
    pub fn accepts_path(&self, path: &Path, is_dir: bool) -> bool {
        let kind = FileKind::guess(path, is_dir).index();
        if !self.accepts(kind) || self.filters.excluded_kinds & (1 << kind) != 0 {
            return false;
        }
        let name = path
            .file_name()
            .map(|name| fold(&name.to_string_lossy()).into_owned())
            .unwrap_or_default();
        let filters = &self.filters;
        if !filters.extensions.is_empty()
            && (is_dir
                || !filters
                    .extensions
                    .iter()
                    .any(|ext| has_extension(name.as_bytes(), ext)))
        {
            return false;
        }
        if filters
            .excluded_extensions
            .iter()
            .any(|ext| has_extension(name.as_bytes(), ext))
            || filters
                .excluded
                .iter()
                .any(|word| name.contains(word.as_str()))
        {
            return false;
        }
        let below = |folder: &Folder| match folder {
            Folder::Path(root) => path.starts_with(root),
            Folder::Name(wanted) => path
                .parent()
                .into_iter()
                .flat_map(Path::components)
                .any(|part| fold(&part.as_os_str().to_string_lossy()).contains(wanted.as_str())),
        };
        filters.folders.iter().all(below) && !filters.excluded_folders.iter().any(below)
    }

    /// Whether the query asks for the modification time or size, which only the disk knows.
    pub fn needs_metadata(&self) -> bool {
        self.filters.needs_metadata()
    }

    /// Whether a file's modification time and size pass `modified:` and `size:`.
    pub fn accepts_metadata(&self, modified: Option<SystemTime>, size: u64) -> bool {
        self.filters.accepts_metadata(modified, size)
    }

    /// The `in:` folders that are paths, to search below.
    pub fn folder_paths(&self) -> Vec<PathBuf> {
        self.filters
            .folders
            .iter()
            .filter_map(|folder| match folder {
                Folder::Path(path) => Some(path.clone()),
                Folder::Name(_) => None,
            })
            .collect()
    }
}

fn mask(kinds: &[FileKind]) -> u16 {
    kinds
        .iter()
        .fold(0, |mask, kind| mask | (1 << kind.index()))
}

/// The span a [`DateSpec`] means at `now`.
fn time_span(
    spec: DateSpec,
    now: &jiff::ZonedDateTime,
) -> (Option<SystemTime>, Option<SystemTime>) {
    use jiff::ToSpan as _;
    use jiff::civil::Date;
    let start_of = |date: Date| -> Option<SystemTime> {
        let zoned = date.to_zoned_datetime(now.time_zone().clone()).ok()?;
        SystemTime::try_from(zoned.timestamp()).ok()
    };
    let now_time = SystemTime::try_from(now.timestamp()).unwrap_or_else(|_| SystemTime::now());
    let today = now.date();
    // From the start of `from` to the start of `to` (exclusive, so one second less).
    let days = |from: Option<Date>, to: Option<Date>| {
        (
            from.and_then(start_of),
            to.and_then(start_of)
                .and_then(|end| end.checked_sub(Duration::from_secs(1))),
        )
    };
    let monday = today
        .checked_sub(i64::from(jiff::civil::Weekday::Monday.until(today.weekday())).days())
        .unwrap_or(today);
    let first_of_month = today.first_of_month();
    let first_of_year = today.first_of_year();
    let add = |date: Date, span: jiff::Span| date.checked_add(span).ok();
    let sub = |date: Date, span: jiff::Span| date.checked_sub(span).ok();
    match spec {
        DateSpec::Today => (start_of(today), None),
        DateSpec::Yesterday => days(sub(today, 1.day()), Some(today)),
        DateSpec::ThisWeek => (start_of(monday), None),
        DateSpec::LastWeek => days(sub(monday, 1.week()), Some(monday)),
        DateSpec::ThisMonth => (start_of(first_of_month), None),
        DateSpec::LastMonth => days(sub(first_of_month, 1.month()), Some(first_of_month)),
        DateSpec::ThisYear => (start_of(first_of_year), None),
        DateSpec::LastYear => days(sub(first_of_year, 1.year()), Some(first_of_year)),
        DateSpec::Within(seconds) => (now_time.checked_sub(Duration::from_secs(seconds)), None),
        DateSpec::OlderThan(seconds) => (None, now_time.checked_sub(Duration::from_secs(seconds))),
        DateSpec::Days(from, to) => days(from, to.and_then(|to| add(to, 1.day()))),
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
    let folders = folder_nodes(tree, &query.filters);
    if query.words.is_empty() {
        return filter_all(tree, query, &folders, limit);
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
            if !node.is_searchable()
                || !query.accepts(node.kind)
                || !query.filters.accepts(tree, id, &folders)
            {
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

/// The index's nodes for the `in:` paths (wanted, then unwanted), where it has them.
fn folder_nodes(tree: &Tree, filters: &Filters) -> Vec<Option<u32>> {
    filters
        .folders
        .iter()
        .chain(&filters.excluded_folders)
        .map(|folder| match folder {
            Folder::Path(path) => tree.lookup(path),
            Folder::Name(_) => None,
        })
        .collect()
}

/// A query of filters alone: every node that passes, shallow and short names first.
fn filter_all(
    tree: &Tree,
    query: &Query,
    folders: &[Option<u32>],
    limit: usize,
) -> (Vec<Hit>, usize) {
    let mut best: BinaryHeap<Hit> = BinaryHeap::with_capacity(limit + 1);
    let mut total = 0;
    for (index, node) in tree.nodes.iter().enumerate() {
        let id = id_of(index);
        if !node.is_searchable()
            || !query.accepts(node.kind)
            || !query.filters.accepts(tree, id, folders)
        {
            continue;
        }
        total += 1;
        let depth = i64::from(tree.depth(id));
        let score = -depth * points::DEPTH - i64::from(node.len) * points::LENGTH;
        let hit = Hit { node: id, score };
        if best.len() < limit {
            best.push(hit);
        } else if best.peek().is_some_and(|worst| hit < *worst) {
            best.pop();
            best.push(hit);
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
    // The name's length does not count: `file-3` and `file-33` match `file` equally well, and
    // the index orders such ties by modification time and name.
    let depth = i64::from(tree.depth(id));
    score - depth * points::DEPTH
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

    /// The drive absolute paths start with on Windows.
    const DRIVE: &str = if cfg!(windows) { "C:" } else { "" };

    /// An absolute path from a Unix-style one.
    fn absolute(path: &str) -> PathBuf {
        PathBuf::from(format!("{DRIVE}{path}"))
    }

    fn tree() -> Tree {
        let mut tree = Tree::default();
        let root = tree.add_root(&absolute("/home/invoices")).expect("root");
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
            .lookup(&absolute("/home/invoices/invoice"))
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
            .lookup(&absolute("/home/invoices/my-invoice-draft.txt"))
            .expect("file");
        assert_eq!(
            match_ranges(&tree, id, &Query::new("draft invoice")),
            [3..10, 11..16]
        );
        let overlapping = match_ranges(&tree, id, &Query::new("voi inv"));
        assert_eq!((overlapping.len(), overlapping.first()), (1, Some(&(3..8))));
    }

    fn with(text: &str) -> Query {
        let now = jiff::civil::date(2026, 3, 18)
            .at(15, 30, 0, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .expect("now");
        Query::from_parsed(&operators::parse(text), &now, Some(&absolute("/home")))
    }

    #[test]
    fn operators_filter_names_and_folders() {
        let tree = tree();
        assert_eq!(names(&tree, &with("invoice ext:pdf")), ["Invoice.pdf"]);
        assert_eq!(names(&tree, &with("invoice kind:pdf")), ["Invoice.pdf"]);
        assert_eq!(
            names(&tree, &with("invoice -draft -kind:folder")),
            ["invoice", "Invoice.pdf", "reinvoiced.txt"]
        );
        assert_eq!(
            names(&tree, &with("ext:pdf in:2026")),
            ["march.pdf", "Invoice.pdf"]
        );
        assert_eq!(
            names(&tree, &with("ext:pdf -in:2026")),
            Vec::<String>::new()
        );
        // Paths, with `~` for the home folder; the root's own name counts as a folder.
        assert_eq!(
            names(&tree, &with("march in:~/invoices/Invoices")),
            ["march.pdf"]
        );
        assert_eq!(
            names(&tree, &with(&format!("march in:{DRIVE}/home"))),
            ["march.pdf"]
        );
        assert_eq!(
            names(&tree, &with(&format!("march in:{DRIVE}/elsewhere"))),
            Vec::<String>::new()
        );
        assert_eq!(names(&tree, &with("ext:txt in:invoices")).len(), 2);
        // Phrases keep their spaces; filters alone match every node that passes.
        assert_eq!(
            names(&tree, &with(r#""invoice-draft""#)),
            ["my-invoice-draft.txt"]
        );
        assert_eq!(
            names(&tree, &with("ext:txt")),
            ["reinvoiced.txt", "my-invoice-draft.txt"]
        );
        assert!(!with("ext:txt").has_words() && !with("ext:txt").is_empty());
    }

    #[test]
    fn times_resolve_against_now() {
        let span = |text: &str| {
            let (from, to) = with(text).filters.modified.expect("a time");
            let secs = |time: Option<SystemTime>| {
                time.map(|time| {
                    time.duration_since(SystemTime::UNIX_EPOCH)
                        .expect("after 1970")
                        .as_secs()
                })
            };
            (secs(from), secs(to))
        };
        let day = |y, m, d| {
            jiff::civil::date(y, m, d)
                .to_zoned_datetime(jiff::tz::TimeZone::UTC)
                .expect("day")
                .timestamp()
                .as_second()
                .cast_unsigned()
        };
        assert_eq!(span("modified:today"), (Some(day(2026, 3, 18)), None));
        assert_eq!(
            span("modified:yesterday"),
            (Some(day(2026, 3, 17)), Some(day(2026, 3, 18) - 1))
        );
        // 2026-03-18 is a Wednesday.
        assert_eq!(span("modified:this-week"), (Some(day(2026, 3, 16)), None));
        assert_eq!(
            span("modified:last-week"),
            (Some(day(2026, 3, 9)), Some(day(2026, 3, 16) - 1))
        );
        assert_eq!(
            span("modified:last-month"),
            (Some(day(2026, 2, 1)), Some(day(2026, 3, 1) - 1))
        );
        assert_eq!(span("modified:this-year"), (Some(day(2026, 1, 1)), None));
        let now = day(2026, 3, 18) + 15 * 3600 + 30 * 60;
        assert_eq!(span("modified:<7d"), (Some(now - 7 * 86_400), None));
        assert_eq!(span("modified:>1h"), (None, Some(now - 3600)));
        assert_eq!(
            span("modified:2026-01..2026-02"),
            (Some(day(2026, 1, 1)), Some(day(2026, 3, 1) - 1))
        );
        let filters = &with("modified:today size:>1k").filters;
        let at = |secs: u64| Some(SystemTime::UNIX_EPOCH + Duration::from_secs(secs));
        assert!(filters.accepts_metadata(at(now), 2048));
        assert!(!filters.accepts_metadata(at(now), 10));
        assert!(!filters.accepts_metadata(at(day(2026, 3, 17)), 2048));
        assert!(!filters.accepts_metadata(None, 2048));
    }

    #[test]
    fn paths_found_elsewhere_pass_name_filters() {
        let home = Path::new("/home/ada");
        let query = |text: &str| {
            Query::from_parsed(
                &operators::parse(text),
                &jiff::ZonedDateTime::now(),
                Some(home),
            )
        };
        let report = Path::new("/home/ada/Work/2026/report.pdf");
        assert!(query("budget").accepts_path(report, false));
        assert!(query("kind:pdf in:work").accepts_path(report, false));
        assert!(query("ext:pdf,docx in:~/Work").accepts_path(report, false));
        assert!(!query("kind:image").accepts_path(report, false));
        assert!(!query("-kind:pdf").accepts_path(report, false));
        assert!(!query("ext:md").accepts_path(report, false));
        assert!(!query("-ext:pdf").accepts_path(report, false));
        assert!(!query("-report").accepts_path(report, false));
        assert!(!query("in:personal").accepts_path(report, false));
        assert!(!query("-in:work").accepts_path(report, false));
        assert!(!query("ext:pdf").accepts_path(Path::new("/home/ada/x.pdf"), true));
        assert_eq!(
            query("in:~/Work in:notes").folder_paths(),
            [home.join("Work")]
        );
        assert!(query("size:>1k").needs_metadata());
        assert!(!query("kind:pdf").needs_metadata());
        assert!(query("size:>1k").accepts_metadata(None, 2048));
    }

    #[test]
    fn word_starts() {
        assert!(starts_word(b"my-file", 3));
        assert!(starts_word(b"file2026", 4));
        assert!(!starts_word(b"profile", 3));
        assert!(starts_word(b"file", 0));
    }
}
