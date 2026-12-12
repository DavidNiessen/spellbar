//! Reading a WordNet database in the WNDB format: sorted `index.*` files searched on disk,
//! `data.*` files read at the offsets the index names, and `*.exc` files of irregular
//! forms. Nothing but the exceptions is kept in memory, until spelling suggestions need
//! the list of words.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

/// A part of speech.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PartOfSpeech {
    /// A noun.
    Noun,
    /// A verb.
    Verb,
    /// An adjective.
    Adjective,
    /// An adverb.
    Adverb,
}

impl PartOfSpeech {
    /// Every part of speech, in the order definitions list them.
    pub const ALL: [Self; 4] = [Self::Noun, Self::Verb, Self::Adjective, Self::Adverb];

    /// Its name, in lower case.
    pub fn name(self) -> &'static str {
        match self {
            Self::Noun => "noun",
            Self::Verb => "verb",
            Self::Adjective => "adjective",
            Self::Adverb => "adverb",
        }
    }

    /// The suffix of its files: `index.noun`, `data.adj`.
    fn file(self) -> &'static str {
        match self {
            Self::Noun => "noun",
            Self::Verb => "verb",
            Self::Adjective => "adj",
            Self::Adverb => "adv",
        }
    }

    /// Endings that make inflected forms, and what replaces them for the base form.
    fn detachments(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Noun => &[
                ("s", ""),
                ("ses", "s"),
                ("xes", "x"),
                ("zes", "z"),
                ("ches", "ch"),
                ("shes", "sh"),
                ("men", "man"),
                ("ies", "y"),
            ],
            Self::Verb => &[
                ("s", ""),
                ("ies", "y"),
                ("es", "e"),
                ("es", ""),
                ("ed", "e"),
                ("ed", ""),
                ("ing", "e"),
                ("ing", ""),
            ],
            Self::Adjective => &[("er", ""), ("est", ""), ("er", "e"), ("est", "e")],
            Self::Adverb => &[],
        }
    }
}

/// One meaning of a word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meaning {
    /// Its part of speech.
    pub pos: PartOfSpeech,
    /// What it means.
    pub definition: String,
    /// Sentences that use it.
    pub examples: Vec<String>,
    /// Other words with this meaning.
    pub synonyms: Vec<String>,
}

/// What a dictionary says about a word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Definition {
    /// The word as the dictionary has it: the base form of what was asked.
    pub word: String,
    /// Its meanings, most common first within each part of speech.
    pub meanings: Vec<Meaning>,
}

/// Every word of a database with its number of meanings.
type Words = Vec<(String, u32)>;

/// A WordNet database in a folder.
#[derive(Debug)]
pub struct WordNet {
    dir: PathBuf,
    exceptions: HashMap<PartOfSpeech, HashMap<String, Vec<String>>>,
    /// Every word with its number of meanings, for spelling suggestions; read when first
    /// needed.
    words: Mutex<Option<Arc<Words>>>,
}

impl WordNet {
    /// The database in `dir`, if its index and data files are there.
    pub fn open(dir: &Path) -> Option<Self> {
        let complete = PartOfSpeech::ALL.iter().all(|pos| {
            dir.join(format!("index.{}", pos.file())).is_file()
                && dir.join(format!("data.{}", pos.file())).is_file()
        });
        if !complete {
            return None;
        }
        let exceptions = PartOfSpeech::ALL
            .iter()
            .map(|pos| {
                let text = std::fs::read_to_string(dir.join(format!("{}.exc", pos.file())))
                    .unwrap_or_default();
                let mut map: HashMap<String, Vec<String>> = HashMap::new();
                for line in text.lines() {
                    let mut words = line.split_whitespace();
                    if let Some(form) = words.next() {
                        map.entry(form.to_owned())
                            .or_default()
                            .extend(words.map(ToOwned::to_owned));
                    }
                }
                (*pos, map)
            })
            .collect();
        Some(Self {
            dir: dir.to_path_buf(),
            exceptions,
            words: Mutex::new(None),
        })
    }

    /// The meanings of `word`, or of its base form (`mice` is `mouse`, `ran` is `run`).
    pub fn define(&self, word: &str) -> Option<Definition> {
        let key = key(word);
        if key.is_empty() {
            return None;
        }
        let mut meanings = Vec::new();
        let mut found_word: Option<String> = None;
        for pos in PartOfSpeech::ALL {
            for base in self.base_forms(&key, pos) {
                let Some(line) = self.index_line(pos, &base) else {
                    continue;
                };
                found_word.get_or_insert_with(|| base.replace('_', " "));
                for offset in offsets(&line) {
                    if let Some(meaning) = self.meaning(pos, offset, &base) {
                        meanings.push(meaning);
                    }
                }
                break;
            }
        }
        Some(Definition {
            word: found_word?,
            meanings,
        })
    }

    /// `form` and the base forms it may be an inflection of, as index keys.
    fn base_forms(&self, form: &str, pos: PartOfSpeech) -> Vec<String> {
        let mut forms = vec![form.to_owned()];
        if let Some(bases) = self.exceptions.get(&pos).and_then(|map| map.get(form)) {
            forms.extend(bases.iter().cloned());
        }
        for (ending, replacement) in pos.detachments() {
            if let Some(stem) = form.strip_suffix(ending)
                && !stem.is_empty()
            {
                forms.push(format!("{stem}{replacement}"));
            }
        }
        let mut seen = std::collections::HashSet::new();
        forms.retain(|form| seen.insert(form.clone()));
        forms
    }

    fn index_line(&self, pos: PartOfSpeech, key: &str) -> Option<String> {
        let path = self.dir.join(format!("index.{}", pos.file()));
        search(&path, key)
            .inspect_err(|error| log::debug!("could not search {}: {error}", path.display()))
            .ok()
            .flatten()
    }

    fn meaning(&self, pos: PartOfSpeech, offset: u64, base: &str) -> Option<Meaning> {
        let path = self.dir.join(format!("data.{}", pos.file()));
        let mut file = BufReader::new(File::open(path).ok()?);
        file.seek(SeekFrom::Start(offset)).ok()?;
        let mut line = String::new();
        file.read_line(&mut line).ok()?;
        parse_data_line(&line, pos, base)
    }

    /// Up to `limit` words spelled like `word`, closest and most common first.
    pub fn suggestions(&self, word: &str, limit: usize) -> Vec<String> {
        let key = key(word);
        let words = self.words();
        let length = key.chars().count();
        let mut scored: Vec<(usize, std::cmp::Reverse<u32>, &str)> = words
            .iter()
            .filter(|(candidate, _)| candidate.chars().count().abs_diff(length) <= 2)
            .filter_map(|(candidate, senses)| {
                let distance = distance(&key, candidate);
                (distance > 0 && distance <= 2).then_some((
                    distance,
                    std::cmp::Reverse(*senses),
                    candidate.as_str(),
                ))
            })
            .collect();
        scored.sort();
        scored
            .into_iter()
            .take(limit)
            .map(|(_, _, word)| word.replace('_', " "))
            .collect()
    }

    fn words(&self) -> Arc<Words> {
        let mut cached = self.words.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(words) = cached.as_ref() {
            return Arc::clone(words);
        }
        let mut senses: HashMap<String, u32> = HashMap::new();
        for pos in PartOfSpeech::ALL {
            let Ok(text) = std::fs::read_to_string(self.dir.join(format!("index.{}", pos.file())))
            else {
                continue;
            };
            for line in text.lines().filter(|line| !line.starts_with(' ')) {
                let mut fields = line.split(' ');
                let Some(word) = fields.next() else { continue };
                let count = fields.nth(1).and_then(|n| n.parse().ok()).unwrap_or(1);
                *senses.entry(word.to_owned()).or_default() += count;
            }
        }
        let words = Arc::new(senses.into_iter().collect::<Vec<_>>());
        *cached = Some(Arc::clone(&words));
        words
    }
}

/// How the index spells a word: lower case, words joined by underscores.
fn key(word: &str) -> String {
    word.trim()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("_")
}

/// The synset offsets at the end of an index line: as many as its synset count.
fn offsets(line: &str) -> Vec<u64> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    let Some(count) = fields.get(2).and_then(|n| n.parse::<usize>().ok()) else {
        return Vec::new();
    };
    fields
        .iter()
        .rev()
        .take(count)
        .rev()
        .filter_map(|offset| offset.parse().ok())
        .collect()
}

/// Reads a synset line of a data file.
pub(crate) fn parse_data_line(line: &str, pos: PartOfSpeech, base: &str) -> Option<Meaning> {
    let (head, gloss) = line.split_once(" | ").unwrap_or((line, ""));
    let fields: Vec<&str> = head.split_whitespace().collect();
    let count = usize::from_str_radix(fields.get(3)?, 16).ok()?;
    let synonyms = (0..count)
        .filter_map(|at| fields.get(4 + at * 2))
        .map(|word| {
            // Adjectives may carry a position marker: `galore(ip)`.
            let word = word.split('(').next().unwrap_or(word);
            word.replace('_', " ")
        })
        .filter(|word| !word.eq_ignore_ascii_case(&base.replace('_', " ")))
        .collect();
    let mut definition = Vec::new();
    let mut examples = Vec::new();
    for part in gloss.trim().split("; ") {
        let part = part.trim();
        if part.starts_with('"') {
            examples.push(part.trim_matches('"').to_owned());
        } else if !part.is_empty() {
            definition.push(part);
        }
    }
    Some(Meaning {
        pos,
        definition: definition.join("; "),
        examples,
        synonyms,
    })
}

/// The line of a sorted index file whose first field is `key`, found by binary search on
/// the file.
pub(crate) fn search(path: &Path, key: &str) -> std::io::Result<Option<String>> {
    let mut file = BufReader::new(File::open(path)?);
    let size = file.get_ref().metadata()?.len();
    // `low` is always the start of a line.
    let (mut low, mut high) = (0u64, size);
    let mut line = String::new();
    while low < high {
        let middle = low + (high - low) / 2;
        let start = if middle == low {
            file.seek(SeekFrom::Start(low))?;
            low
        } else {
            // Skip the rest of the line that `middle - 1` is in.
            file.seek(SeekFrom::Start(middle - 1))?;
            let mut skipped = Vec::new();
            let read = file.read_until(b'\n', &mut skipped)?;
            middle - 1 + read as u64
        };
        line.clear();
        let read = file.by_ref().take(64 * 1024).read_line(&mut line)?;
        if read == 0 || start >= high {
            high = middle;
            continue;
        }
        let field = line.split(' ').next().unwrap_or("");
        match field.cmp(key) {
            Ordering::Equal => return Ok(Some(line.trim_end().to_owned())),
            Ordering::Less => low = start + read as u64,
            Ordering::Greater => high = middle,
        }
    }
    Ok(None)
}

/// The edit distance of two words, counting a swap of neighbours as one edit.
fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut rows = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in rows.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in rows[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (rows[i - 1][j] + 1)
                .min(rows[i][j - 1] + 1)
                .min(rows[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[i - 2][j - 2] + 1);
            }
            rows[i][j] = best;
        }
    }
    rows[a.len()][b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_spelling_distance() {
        assert_eq!(distance("recieve", "receive"), 1);
        assert_eq!(distance("dog", "dog"), 0);
        assert_eq!(distance("dg", "dog"), 1);
        assert_eq!(distance("kitten", "sitting"), 3);
    }

    #[test]
    fn reads_index_and_data_lines() {
        assert_eq!(
            offsets("good n 4 4 @ ~ ! = 4 0 05237577 04920474 05219846 03125611"),
            vec![5_237_577, 4_920_474, 5_219_846, 3_125_611]
        );
        let meaning = parse_data_line(
            "01130593 00 a 03 good 1 full(p) 0 commodity 0 000 | having desirable qualities; \"good news\"; \"a good knife\"  \n",
            PartOfSpeech::Adjective,
            "good",
        )
        .expect("meaning");
        assert_eq!(meaning.definition, "having desirable qualities");
        assert_eq!(meaning.examples, vec!["good news", "a good knife"]);
        assert_eq!(meaning.synonyms, vec!["full", "commodity"]);
    }

    #[test]
    fn searches_sorted_files() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("index.noun");
        let mut text = String::from("  1 license line\n  2 more license\n");
        let words: Vec<String> = (0..500).map(|n| format!("word{n:04}")).collect();
        for word in &words {
            text.push_str(word);
            text.push_str(" n 1 0 1 0 00000001\n");
        }
        std::fs::write(&path, &text).expect("write");
        for word in [&words[0], &words[1], &words[250], &words[499]] {
            let line = search(&path, word).expect("search").expect(word);
            assert!(line.starts_with(word.as_str()));
        }
        assert_eq!(search(&path, "aaa").expect("search"), None);
        assert_eq!(search(&path, "word0250x").expect("search"), None);
        assert_eq!(search(&path, "zzz").expect("search"), None);
    }
}
