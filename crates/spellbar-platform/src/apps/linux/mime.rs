//! MIME type detection with the shared-mime-info database, as file managers do it.
//!
//! Implements the parts of the Shared MIME-info Database specification (0.21) that
//! detecting a file's type needs, reading the files `update-mime-database` writes into each
//! `mime` folder of the XDG data directories:
//!
//! - `globs2`: weighted file name patterns. Folders of higher priority replace the patterns
//!   of a type (and `__NOGLOBS__` removes them).
//! - `magic`: content rules with priorities, nested by indent.
//! - `subclasses` and `aliases`: the type hierarchy and old names of types.
//!
//! [`MimeDb::detect`] follows the specification's recommended order: folders are
//! `inode/directory`; a single best name match wins; otherwise the content decides among
//! several name matches or stands alone; files nothing matches are `text/plain` when they
//! look like text and `application/octet-stream` otherwise. Empty files count as text, so
//! they can be opened with an editor.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read as _;
use std::path::{Path, PathBuf};

use crate::files::FOLDER_MIME_TYPE;
use crate::{Error, Result};

/// The type of text files that nothing more specific matches; every `text/*` type is a
/// subclass of it.
pub(crate) const TEXT_PLAIN: &str = "text/plain";
/// The type of files that are neither text nor matched by anything.
pub(crate) const OCTET_STREAM: &str = "application/octet-stream";

/// The most content read for magic rules, whatever the rules ask for.
const MAX_SNIFF_BYTES: usize = 64 * 1024;
/// Content read to decide whether an unknown file is text.
const TEXT_SNIFF_BYTES: usize = 4096;
/// The `globs2` pattern that removes a type's patterns from folders of lower priority.
const NO_GLOBS: &str = "__NOGLOBS__";
/// The first line of a `magic` file.
const MAGIC_HEADER: &[u8] = b"MIME-Magic\0\n";

/// A file name pattern of `globs2`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Glob {
    weight: u32,
    mime_type: String,
    pattern: String,
    case_sensitive: bool,
}

/// One line of a magic section: compares bytes at an offset (or in a range of offsets).
#[derive(Debug, Clone, PartialEq, Eq)]
struct MagicRule {
    indent: u32,
    offset: usize,
    value: Vec<u8>,
    mask: Option<Vec<u8>>,
    range: usize,
}

/// A `[priority:type]` section of a magic file.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MagicSection {
    priority: u32,
    mime_type: String,
    rules: Vec<MagicRule>,
}

/// The shared-mime-info database of every `mime` folder, merged.
#[derive(Debug, Clone, Default)]
pub(crate) struct MimeDb {
    globs: Vec<Glob>,
    magic: Vec<MagicSection>,
    /// Explicit parents by type, from `subclasses`.
    parents: HashMap<String, Vec<String>>,
    /// Canonical type by alias, from `aliases`.
    aliases: HashMap<String, String>,
}

impl MimeDb {
    /// Reads the database from the `mime` folders below `data_dirs`, in priority order.
    /// Missing or unreadable files are skipped: a database without them detects less.
    pub(crate) fn load(data_dirs: &[PathBuf]) -> Self {
        let mut db = Self::default();
        let mut globbed: HashSet<String> = HashSet::new();
        for dir in data_dirs.iter().map(|dir| dir.join("mime")) {
            let read = |name: &str| std::fs::read(dir.join(name)).ok();
            if let Some(text) = read("globs2") {
                db.add_globs(&String::from_utf8_lossy(&text), &mut globbed);
            }
            if let Some(bytes) = read("magic") {
                db.add_magic(&bytes);
            }
            if let Some(text) = read("subclasses") {
                db.add_subclasses(&String::from_utf8_lossy(&text));
            }
            if let Some(text) = read("aliases") {
                db.add_aliases(&String::from_utf8_lossy(&text));
            }
        }
        db.finish();
        db
    }

    /// A database from the contents of its files, for tests: one `(globs2, magic,
    /// subclasses, aliases)` tuple per folder, in priority order.
    #[cfg(test)]
    pub(crate) fn from_files(folders: &[(&str, &[u8], &str, &str)]) -> Self {
        let mut db = Self::default();
        let mut globbed = HashSet::new();
        for (globs, magic, subclasses, aliases) in folders {
            db.add_globs(globs, &mut globbed);
            db.add_magic(magic);
            db.add_subclasses(subclasses);
            db.add_aliases(aliases);
        }
        db.finish();
        db
    }

    /// Adds the patterns of one folder. Types that a folder of higher priority already gave
    /// patterns (or removed them from) keep those.
    fn add_globs(&mut self, text: &str, globbed: &mut HashSet<String>) {
        let mut here: Vec<Glob> = Vec::new();
        let mut cleared: HashSet<String> = HashSet::new();
        for line in text.lines() {
            let line = line.trim_end_matches('\r');
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut fields = line.splitn(4, ':');
            let (Some(weight), Some(mime_type), Some(pattern)) =
                (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            let Ok(weight) = weight.trim().parse::<u32>() else {
                continue;
            };
            let flags = fields.next().unwrap_or_default();
            let mime_type = mime_type.trim().to_ascii_lowercase();
            if mime_type.is_empty() || pattern.is_empty() || globbed.contains(&mime_type) {
                continue;
            }
            if pattern == NO_GLOBS {
                cleared.insert(mime_type);
                continue;
            }
            here.push(Glob {
                weight,
                mime_type,
                pattern: pattern.to_owned(),
                case_sensitive: flags.split(',').any(|flag| flag == "cs"),
            });
        }
        for glob in &here {
            cleared.insert(glob.mime_type.clone());
        }
        self.globs.extend(here);
        globbed.extend(cleared);
    }

    /// Adds the sections of one magic file. Malformed files are skipped from the first
    /// error on, as other readers do.
    fn add_magic(&mut self, bytes: &[u8]) {
        let Some(mut rest) = bytes.strip_prefix(MAGIC_HEADER) else {
            return;
        };
        let mut section: Option<MagicSection> = None;
        while !rest.is_empty() {
            if rest[0] == b'[' {
                let Some(end) = rest.iter().position(|&b| b == b'\n') else {
                    break;
                };
                let header = String::from_utf8_lossy(&rest[1..end]);
                rest = &rest[end + 1..];
                self.magic.extend(section.take());
                let Some((priority, mime_type)) = header
                    .strip_suffix(']')
                    .and_then(|header| header.split_once(':'))
                else {
                    continue;
                };
                section = priority.parse().ok().map(|priority| MagicSection {
                    priority,
                    mime_type: mime_type.to_ascii_lowercase(),
                    rules: Vec::new(),
                });
                continue;
            }
            let Some((rule, remaining)) = parse_magic_rule(rest) else {
                // An unknown or broken line: skip to the next one.
                match rest.iter().position(|&b| b == b'\n') {
                    Some(end) => {
                        rest = &rest[end + 1..];
                        continue;
                    }
                    None => break,
                }
            };
            rest = remaining;
            if let Some(section) = &mut section {
                section.rules.push(rule);
            }
        }
        self.magic.extend(section);
    }

    fn add_subclasses(&mut self, text: &str) {
        for (child, parent) in pairs(text) {
            let parents = self.parents.entry(child).or_default();
            if !parents.contains(&parent) {
                parents.push(parent);
            }
        }
    }

    fn add_aliases(&mut self, text: &str) {
        for (alias, canonical) in pairs(text) {
            self.aliases.entry(alias).or_insert(canonical);
        }
    }

    /// Orders magic by priority, keeping the order of equal priorities, and resolves
    /// aliases in the hierarchy.
    fn finish(&mut self) {
        self.magic
            .sort_by_key(|section| std::cmp::Reverse(section.priority));
        let parents = std::mem::take(&mut self.parents);
        for (child, list) in parents {
            let child = self.unalias(&child);
            let resolved: Vec<String> = list.iter().map(|p| self.unalias(p)).collect();
            let entry = self.parents.entry(child).or_default();
            for parent in resolved {
                if !entry.contains(&parent) {
                    entry.push(parent);
                }
            }
        }
    }

    /// The canonical name of `mime_type`, lower-cased.
    pub(crate) fn unalias(&self, mime_type: &str) -> String {
        let lower = mime_type.trim().to_ascii_lowercase();
        self.aliases.get(&lower).cloned().unwrap_or(lower)
    }

    /// `mime_type` followed by the types it is a subclass of, nearest first: the explicit
    /// parents of `subclasses`, then `text/plain` for text types. The implicit parent
    /// `application/octet-stream` of every file type is left out: applications that open
    /// any file (hex editors) are not suggestions for a particular one.
    pub(crate) fn ancestors(&self, mime_type: &str) -> Vec<String> {
        let start = self.unalias(mime_type);
        let mut out = vec![start.clone()];
        let mut queue = VecDeque::from([start]);
        while let Some(current) = queue.pop_front() {
            let mut next: Vec<String> = self.parents.get(&current).cloned().unwrap_or_default();
            if current.starts_with("text/") && current != TEXT_PLAIN {
                next.push(TEXT_PLAIN.to_owned());
            }
            for parent in next {
                if parent != OCTET_STREAM && !out.contains(&parent) {
                    out.push(parent.clone());
                    queue.push_back(parent);
                }
            }
        }
        // Text types reach text/plain last, after their explicit parents.
        if let Some(index) = out.iter().position(|t| t == TEXT_PLAIN)
            && index != 0
        {
            let text = out.remove(index);
            out.push(text);
        }
        out
    }

    /// Whether `mime_type` is `ancestor` or one of its subclasses.
    pub(crate) fn is_a(&self, mime_type: &str, ancestor: &str) -> bool {
        let ancestor = self.unalias(ancestor);
        (ancestor == OCTET_STREAM && !mime_type.starts_with("inode/"))
            || self.ancestors(mime_type).contains(&ancestor)
    }

    /// The types whose patterns match `file_name` best. Patterns that match with the case
    /// as written come first (so `*.C` beats `*.c` for `main.C`), then those that only
    /// match case-insensitively; within each, the highest weight, then the longest pattern
    /// wins. Several types come back only when they tie.
    pub(crate) fn match_name(&self, file_name: &str) -> Vec<String> {
        let exact = self.best_globs(|glob| glob_matches(&glob.pattern, file_name));
        if !exact.is_empty() {
            return exact;
        }
        let lower = file_name.to_lowercase();
        self.best_globs(|glob| {
            !glob.case_sensitive && glob_matches(&glob.pattern.to_lowercase(), &lower)
        })
    }

    fn best_globs(&self, matches: impl Fn(&Glob) -> bool) -> Vec<String> {
        let mut best: Option<(u32, usize)> = None;
        let mut types: Vec<String> = Vec::new();
        for glob in self.globs.iter().filter(|glob| matches(glob)) {
            let rank = (glob.weight, glob.pattern.chars().count());
            let mime_type = self.unalias(&glob.mime_type);
            match best {
                Some(current) if rank < current => {}
                Some(current) if rank == current => {
                    if !types.contains(&mime_type) {
                        types.push(mime_type);
                    }
                }
                _ => {
                    best = Some(rank);
                    types = vec![mime_type];
                }
            }
        }
        types
    }

    /// The type of the first magic section, in priority order, that `data` matches.
    pub(crate) fn match_content(&self, data: &[u8]) -> Option<String> {
        self.magic
            .iter()
            .find(|section| section_matches(&section.rules, data))
            .map(|section| self.unalias(&section.mime_type))
    }

    /// The most bytes any magic rule looks at.
    fn sniff_len(&self) -> usize {
        self.magic
            .iter()
            .flat_map(|section| &section.rules)
            .map(|rule| {
                rule.offset
                    .saturating_add(rule.range)
                    .saturating_add(rule.value.len())
            })
            .max()
            .unwrap_or(0)
            .clamp(TEXT_SNIFF_BYTES, MAX_SNIFF_BYTES)
    }

    /// The MIME type of the file or folder at `path`.
    pub(crate) fn detect(&self, path: &Path) -> Result<String> {
        let metadata = std::fs::metadata(path).map_err(|err| Error::io(path, err))?;
        if metadata.is_dir() {
            return Ok(FOLDER_MIME_TYPE.to_owned());
        }
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let by_name = self.match_name(&name);
        if by_name.len() == 1 {
            return Ok(by_name.into_iter().next().unwrap_or_default());
        }
        let mut data = Vec::new();
        if metadata.is_file() {
            let file = std::fs::File::open(path).map_err(|err| Error::io(path, err))?;
            file.take(self.sniff_len() as u64)
                .read_to_end(&mut data)
                .map_err(|err| Error::io(path, err))?;
        }
        Ok(self.decide(&by_name, &data))
    }

    /// Chooses among the name matches with the content, as the specification recommends.
    pub(crate) fn decide(&self, by_name: &[String], data: &[u8]) -> String {
        let by_content = self.match_content(data);
        if let Some(first) = by_name.first() {
            // The most specific name match that the content confirms.
            if let Some(content) = &by_content
                && let Some(fitting) = by_name
                    .iter()
                    .rev() // max_by_key keeps the last of equals: prefer the first match.
                    .filter(|t| self.is_a(t, content))
                    .max_by_key(|t| self.ancestors(t).len())
            {
                return fitting.clone();
            }
            return first.clone();
        }
        if let Some(content) = by_content {
            return content;
        }
        if looks_like_text(&data[..data.len().min(TEXT_SNIFF_BYTES)]) {
            TEXT_PLAIN.to_owned()
        } else {
            OCTET_STREAM.to_owned()
        }
    }
}

/// `first second` pairs, one per line, as in `subclasses` and `aliases`.
fn pairs(text: &str) -> impl Iterator<Item = (String, String)> + '_ {
    text.lines().filter_map(|line| {
        let mut parts = line.split_whitespace();
        let first = parts.next()?.to_ascii_lowercase();
        let second = parts.next()?.to_ascii_lowercase();
        (!first.starts_with('#')).then_some((first, second))
    })
}

/// Parses `[indent]>offset=LLvalue[&mask][~word][+range]\n`; returns the rule and the
/// rest of the input.
fn parse_magic_rule(input: &[u8]) -> Option<(MagicRule, &[u8])> {
    let (indent, rest) = parse_number(input).unwrap_or((0, input));
    let rest = rest.strip_prefix(b">")?;
    let (offset, rest) = parse_number(rest)?;
    let rest = rest.strip_prefix(b"=")?;
    let (&[high, low], rest) = rest.split_first_chunk::<2>()?;
    let len = usize::from(u16::from_be_bytes([high, low]));
    if rest.len() < len {
        return None;
    }
    let (value, mut rest) = rest.split_at(len);
    let mut mask = None;
    if let Some(after) = rest.strip_prefix(b"&") {
        if after.len() < len {
            return None;
        }
        let (bytes, after) = after.split_at(len);
        mask = Some(bytes.to_vec());
        rest = after;
    }
    let mut word_size = 1;
    if let Some(after) = rest.strip_prefix(b"~") {
        let (size, after) = parse_number(after)?;
        word_size = size;
        rest = after;
    }
    let mut range = 1;
    if let Some(after) = rest.strip_prefix(b"+") {
        let (length, after) = parse_number(after)?;
        range = length.max(1);
        rest = after;
    }
    let rest = rest.strip_prefix(b"\n")?;
    let mut rule = MagicRule {
        indent: u32::try_from(indent).ok()?,
        offset,
        value: value.to_vec(),
        mask,
        range,
    };
    // Values of 16 and 32 bit words are stored big-endian; compare in the host's order.
    if cfg!(target_endian = "little") && matches!(word_size, 2 | 4) && len % word_size == 0 {
        swap_words(&mut rule.value, word_size);
        if let Some(mask) = &mut rule.mask {
            swap_words(mask, word_size);
        }
    }
    Some((rule, rest))
}

fn swap_words(bytes: &mut [u8], word_size: usize) {
    for word in bytes.chunks_exact_mut(word_size) {
        word.reverse();
    }
}

/// A decimal number at the start of `input`.
fn parse_number(input: &[u8]) -> Option<(usize, &[u8])> {
    let digits = input.iter().take_while(|b| b.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    let number = std::str::from_utf8(&input[..digits]).ok()?.parse().ok()?;
    Some((number, &input[digits..]))
}

/// Whether a section's rules match: a top-level rule matches when its bytes match and, if
/// it has nested rules, one of those matches too.
fn section_matches(rules: &[MagicRule], data: &[u8]) -> bool {
    let mut index = 0;
    while index < rules.len() {
        let end = subtree_end(rules, index);
        if rules[index].indent == 0 && subtree_matches(rules, index, end, data) {
            return true;
        }
        index = end;
    }
    false
}

/// The index after the rules nested below `rules[index]`.
fn subtree_end(rules: &[MagicRule], index: usize) -> usize {
    let indent = rules[index].indent;
    rules[index + 1..]
        .iter()
        .position(|rule| rule.indent <= indent)
        .map_or(rules.len(), |offset| index + 1 + offset)
}

fn subtree_matches(rules: &[MagicRule], index: usize, end: usize, data: &[u8]) -> bool {
    if !rule_matches(&rules[index], data) {
        return false;
    }
    let child_indent = rules[index].indent + 1;
    let mut child = index + 1;
    let mut has_children = false;
    while child < end {
        let child_end = subtree_end(rules, child);
        if rules[child].indent == child_indent {
            has_children = true;
            if subtree_matches(rules, child, child_end, data) {
                return true;
            }
        }
        child = child_end;
    }
    !has_children
}

fn rule_matches(rule: &MagicRule, data: &[u8]) -> bool {
    let len = rule.value.len();
    (rule.offset..rule.offset.saturating_add(rule.range)).any(|start| {
        let Some(bytes) = data.get(start..start.saturating_add(len)) else {
            return false;
        };
        match &rule.mask {
            None => bytes == rule.value.as_slice(),
            Some(mask) => bytes
                .iter()
                .zip(&rule.value)
                .zip(mask)
                .all(|((byte, value), mask)| byte & mask == value & mask),
        }
    })
}

/// Whether `data` reads as text: UTF-8 (a character cut off at the end is fine) without
/// control characters other than whitespace, form feed and escape.
pub(crate) fn looks_like_text(data: &[u8]) -> bool {
    let text = match std::str::from_utf8(data) {
        Ok(text) => text,
        Err(err) if err.error_len().is_none() => {
            // Only the last character is incomplete.
            std::str::from_utf8(&data[..err.valid_up_to()]).unwrap_or_default()
        }
        Err(_) => return false,
    };
    !text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r' | '\u{c}' | '\u{1b}'))
}

/// Matches a file name against a shell glob: `*`, `?` and `[...]` classes (with `!` or `^`
/// negation and ranges). Both are compared as given; fold case before for
/// case-insensitive patterns.
pub(crate) fn glob_matches(pattern: &str, name: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let name: Vec<char> = name.chars().collect();
    // Iterative matching with backtracking to the last `*`.
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        if p < pattern.len() {
            match pattern[p] {
                '*' => {
                    star = Some((p, n));
                    p += 1;
                    continue;
                }
                '?' => {
                    p += 1;
                    n += 1;
                    continue;
                }
                '[' => {
                    if let Some((matched, next)) = match_class(&pattern, p, name[n]) {
                        if matched {
                            p = next;
                            n += 1;
                            continue;
                        }
                    } else if name[n] == '[' {
                        // An unclosed bracket is a literal.
                        p += 1;
                        n += 1;
                        continue;
                    }
                }
                literal if literal == name[n] => {
                    p += 1;
                    n += 1;
                    continue;
                }
                _ => {}
            }
        }
        match star {
            Some((star_p, star_n)) => {
                p = star_p + 1;
                n = star_n + 1;
                star = Some((star_p, star_n + 1));
            }
            None => return false,
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

/// Matches `c` against the class starting at `pattern[start] == '['`. Returns whether it
/// matched and the index after the class, or `None` when the class is not closed.
fn match_class(pattern: &[char], start: usize, c: char) -> Option<(bool, usize)> {
    let mut i = start + 1;
    let negated = matches!(pattern.get(i), Some('!' | '^'));
    if negated {
        i += 1;
    }
    let mut matched = false;
    let mut first = true;
    loop {
        let current = *pattern.get(i)?;
        if current == ']' && !first {
            return Some((matched != negated, i + 1));
        }
        first = false;
        if pattern.get(i + 1) == Some(&'-')
            && let Some(&end) = pattern.get(i + 2)
            && end != ']'
        {
            matched |= (current..=end).contains(&c);
            i += 3;
        } else {
            matched |= current == c;
            i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GLOBS: &str = "\
# This file was automatically generated by the
# update-mime-database command. DO NOT EDIT!
50:text/plain:*.txt
50:text/x-csrc:*.c
50:text/x-c++src:*.C:cs
50:text/x-c++src:*.cpp
50:application/x-ole-storage:*.doc
50:application/msword:*.doc
50:application/x-compressed-tar:*.tar.gz
50:application/gzip:*.gz
80:text/x-makefile:makefile
10:text/x-readme:README*
50:image/png:*.png
50:application/x-trash:*~
50:image/x-new:*.[Nn][Ee][Ww]
";

    fn magic(sections: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = MAGIC_HEADER.to_vec();
        for (header, rules) in sections {
            out.extend_from_slice(header.as_bytes());
            out.push(b'\n');
            out.extend_from_slice(rules);
        }
        out
    }

    fn rule(indent: &str, offset: usize, value: &[u8], extra: &str) -> Vec<u8> {
        let mut out = format!("{indent}>{offset}=").into_bytes();
        let len = u16::try_from(value.len()).expect("short value");
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(value);
        out.extend_from_slice(extra.as_bytes());
        out.push(b'\n');
        out
    }

    fn db() -> MimeDb {
        let png = rule("", 0, b"\x89PNG", "");
        let ole = rule("", 0, b"\xd0\xcf\x11\xe0", "");
        // A gzip file whose nested rule needs "ustar" at 257 is a compressed tar.
        let mut gzip = rule("", 0, b"\x1f\x8b", "");
        gzip.extend(rule("1", 257, b"ustar", ""));
        let plain_gzip = rule("", 0, b"\x1f\x8b", "");
        let html = rule("", 0, b"<html", "+64");
        let magic = magic(&[
            ("[50:image/png]", &png),
            ("[50:application/x-ole-storage]", &ole),
            ("[60:application/x-compressed-tar]", &gzip),
            ("[40:application/gzip]", &plain_gzip),
            ("[40:text/html]", &html),
        ]);
        MimeDb::from_files(&[(
            GLOBS,
            &magic,
            "application/msword application/x-ole-storage\n\
             text/x-c++src text/x-csrc\n\
             application/x-compressed-tar application/gzip\n",
            "application/x-msword application/msword\ntext/x-c text/x-csrc\n",
        )])
    }

    #[test]
    fn globs_match_like_the_shell() {
        assert!(glob_matches("*.txt", "notes.txt"));
        assert!(!glob_matches("*.txt", "notes.txt.bak"));
        assert!(glob_matches("README*", "README.md"));
        assert!(glob_matches("*.[Nn][Ee][Ww]", "a.NeW"));
        assert!(!glob_matches("*.[!a-c]", "x.b"));
        assert!(glob_matches("*.[!a-c]", "x.d"));
        assert!(glob_matches("?.c", "a.c"));
        assert!(!glob_matches("?.c", "ab.c"));
        assert!(glob_matches("*~", "file~"));
        assert!(glob_matches("[ab", "[ab"));
        assert!(glob_matches("*a*b*c", "xxaxxbxxc"));
        assert!(!glob_matches("*a*b*c", "xxaxxcxxb"));
        assert!(glob_matches("[]]x", "]x"));
    }

    #[test]
    fn names_match_by_weight_then_length() {
        let db = db();
        assert_eq!(db.match_name("notes.TXT"), ["text/plain"]);
        assert_eq!(db.match_name("Makefile"), ["text/x-makefile"]);
        // *.tar.gz is longer than *.gz.
        assert_eq!(db.match_name("a.tar.gz"), ["application/x-compressed-tar"]);
        assert_eq!(db.match_name("a.gz"), ["application/gzip"]);
        // Case-sensitive patterns only match as written; *.cpp is case-insensitive.
        assert_eq!(db.match_name("a.C"), ["text/x-c++src"]);
        assert_eq!(db.match_name("a.c"), ["text/x-csrc"]);
        assert_eq!(db.match_name("a.CPP"), ["text/x-c++src"]);
        // Weight beats length.
        assert_eq!(db.match_name("README.txt"), ["text/plain"]);
        // Ties come back together.
        assert_eq!(
            db.match_name("letter.doc"),
            ["application/x-ole-storage", "application/msword"]
        );
        assert!(db.match_name("photo.jpeg").is_empty());
    }

    #[test]
    fn higher_priority_folders_replace_a_types_globs() {
        let user = "50:text/x-custom:*.cust\n50:image/png:*.pngx\n50:text/plain:__NOGLOBS__\n";
        let db = MimeDb::from_files(&[(user, b"", "", ""), (GLOBS, b"", "", "")]);
        assert_eq!(db.match_name("a.cust"), ["text/x-custom"]);
        assert_eq!(db.match_name("a.pngx"), ["image/png"]);
        assert!(db.match_name("a.png").is_empty());
        assert!(db.match_name("a.txt").is_empty());
        assert_eq!(db.match_name("a.c"), ["text/x-csrc"]);
    }

    #[test]
    fn magic_rules_nest_and_have_ranges() {
        let db = db();
        assert_eq!(
            db.match_content(b"\x89PNG\r\n").as_deref(),
            Some("image/png")
        );
        let mut tar = vec![0u8; 300];
        tar[..2].copy_from_slice(b"\x1f\x8b");
        tar[257..262].copy_from_slice(b"ustar");
        assert_eq!(
            db.match_content(&tar).as_deref(),
            Some("application/x-compressed-tar")
        );
        assert_eq!(
            db.match_content(b"\x1f\x8b\x08").as_deref(),
            Some("application/gzip")
        );
        assert_eq!(
            db.match_content(b"\n\n  <html>").as_deref(),
            Some("text/html")
        );
        assert_eq!(db.match_content(b"plain words"), None);
    }

    #[test]
    fn magic_masks_and_word_sizes() {
        let mut masked = b">0=".to_vec();
        masked.extend_from_slice(&2u16.to_be_bytes());
        masked.extend_from_slice(b"AB&\xff\xdf\n");
        let mut word = b">0=".to_vec();
        word.extend_from_slice(&2u16.to_be_bytes());
        word.extend_from_slice(&[0x12, 0x34]);
        word.extend_from_slice(b"~2\n");
        let db = MimeDb::from_files(&[(
            "",
            &magic(&[("[50:x/masked]", &masked), ("[40:x/word]", &word)]),
            "",
            "",
        )]);
        assert_eq!(db.match_content(b"Ab").as_deref(), Some("x/masked"));
        assert_eq!(db.match_content(b"AB").as_deref(), Some("x/masked"));
        let host_order = 0x1234u16.to_ne_bytes();
        assert_eq!(db.match_content(&host_order).as_deref(), Some("x/word"));
    }

    #[test]
    fn broken_magic_is_skipped() {
        assert!(
            MimeDb::from_files(&[("", b"not magic", "", "")])
                .magic
                .is_empty()
        );
        let mut bytes = magic(&[("[50:x/ok]", &rule("", 0, b"OK", ""))]);
        bytes.extend_from_slice(b"[50:x/broken]\n>zz\n");
        bytes.extend_from_slice(b"[50:x/after]\n");
        bytes.extend(rule("", 0, b"AF", ""));
        let db = MimeDb::from_files(&[("", &bytes, "", "")]);
        assert_eq!(db.match_content(b"OK").as_deref(), Some("x/ok"));
        assert_eq!(db.match_content(b"AF").as_deref(), Some("x/after"));
    }

    #[test]
    fn ancestors_follow_subclasses_and_text() {
        let db = db();
        assert_eq!(
            db.ancestors("text/x-c++src"),
            ["text/x-c++src", "text/x-csrc", "text/plain"]
        );
        assert_eq!(
            db.ancestors("application/x-msword"),
            ["application/msword", "application/x-ole-storage"]
        );
        assert_eq!(db.ancestors("text/plain"), ["text/plain"]);
        assert_eq!(db.ancestors("inode/directory"), ["inode/directory"]);
        assert!(db.is_a("application/msword", "application/x-ole-storage"));
        assert!(db.is_a("image/png", OCTET_STREAM));
        assert!(!db.is_a("inode/directory", OCTET_STREAM));
        assert!(db.is_a("text/x-c", "text/plain"));
    }

    #[test]
    fn content_settles_conflicting_names() {
        let db = db();
        // An OLE document named .doc is a Word file; plain text with that name is the
        // first name match.
        assert_eq!(
            db.decide(&db.match_name("a.doc"), b"\xd0\xcf\x11\xe0rest"),
            "application/msword"
        );
        assert_eq!(
            db.decide(&db.match_name("a.doc"), b"hello"),
            "application/x-ole-storage"
        );
        assert_eq!(db.decide(&[], b"\x89PNG"), "image/png");
        assert_eq!(db.decide(&[], b"just text\n"), TEXT_PLAIN);
        assert_eq!(db.decide(&[], b""), TEXT_PLAIN);
        assert_eq!(db.decide(&[], b"\x00\x01\x02"), OCTET_STREAM);
    }

    #[test]
    fn text_detection() {
        assert!(looks_like_text(b"plain\ttext\r\n"));
        assert!(looks_like_text("Grüße".as_bytes()));
        // A multi-byte character cut off at the end.
        assert!(looks_like_text(&"ü".as_bytes()[..1]));
        assert!(!looks_like_text(b"a\x00b"));
        assert!(!looks_like_text(b"\xff\xfe"));
    }

    #[test]
    fn detects_files_and_folders() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db = db();
        assert_eq!(db.detect(dir.path()).expect("folder"), FOLDER_MIME_TYPE);
        let notes = dir.path().join("notes.txt");
        std::fs::write(&notes, "hi").expect("write");
        assert_eq!(db.detect(&notes).expect("text"), "text/plain");
        let picture = dir.path().join("picture");
        std::fs::write(&picture, b"\x89PNG\r\n\x1a\n").expect("write");
        assert_eq!(db.detect(&picture).expect("png"), "image/png");
        let unknown = dir.path().join("data.bin");
        std::fs::write(&unknown, b"\x00\x00").expect("write");
        assert_eq!(db.detect(&unknown).expect("binary"), OCTET_STREAM);
        assert!(db.detect(&dir.path().join("missing")).is_err());
    }

    #[test]
    fn loads_folders_from_disk() {
        let high = tempfile::tempdir().expect("tempdir");
        let low = tempfile::tempdir().expect("tempdir");
        let write = |dir: &Path, name: &str, contents: &[u8]| {
            std::fs::create_dir_all(dir.join("mime")).expect("mkdir");
            std::fs::write(dir.join("mime").join(name), contents).expect("write");
        };
        write(high.path(), "globs2", b"50:text/markdown:*.md\n");
        write(
            low.path(),
            "globs2",
            b"50:text/x-markdown:*.md\n50:text/plain:*.txt\n",
        );
        write(low.path(), "aliases", b"text/x-markdown text/markdown\n");
        let db = MimeDb::load(&[high.path().to_path_buf(), low.path().to_path_buf()]);
        assert_eq!(db.match_name("a.md"), ["text/markdown"]);
        assert_eq!(db.match_name("a.txt"), ["text/plain"]);
        assert_eq!(db.unalias("Text/X-Markdown"), "text/markdown");
    }
}
