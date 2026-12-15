//! Three-way merges of config files: what two computers changed since they last agreed.
//!
//! A file only one side changed takes that side's version. A text file both changed is
//! merged line by line: changes to different parts of the file are combined, changes to
//! the same lines (or lines next to each other) are a conflict. Conflicts are never
//! decided silently: the merge keeps this computer's version and lists the conflict, with
//! both versions and the text with conflict markers, for the user to choose.

use std::collections::BTreeSet;

use serde::Serialize;

use crate::diff::{Op, line_ops, lines};
use crate::tree::{File, Tree};

/// Marks the start of this computer's lines in a conflict.
pub const MARKER_OURS: &str = "<<<<<<< this computer";
/// Separates the two sides of a conflict.
pub const MARKER_SPLIT: &str = "=======";
/// Marks the end of the other side's lines in a conflict.
pub const MARKER_THEIRS: &str = ">>>>>>> other computer";

/// A stretch of the base text one side replaced.
#[derive(Debug, Clone)]
struct Hunk<'a> {
    /// Lines `start..end` of the base.
    start: usize,
    end: usize,
    /// What they became.
    lines: Vec<&'a str>,
}

fn hunks<'a>(base: &[&str], side: &[&'a str]) -> Vec<Hunk<'a>> {
    let mut out: Vec<Hunk<'a>> = Vec::new();
    let mut open: Option<Hunk<'a>> = None;
    let mut position = 0;
    for op in line_ops(base, side) {
        match op {
            Op::Equal(i, _) => {
                if let Some(hunk) = open.take() {
                    out.push(hunk);
                }
                position = i + 1;
            }
            Op::Delete(i) => {
                let hunk = open.get_or_insert(Hunk {
                    start: i,
                    end: i,
                    lines: Vec::new(),
                });
                hunk.end = i + 1;
                position = i + 1;
            }
            Op::Insert(j) => {
                open.get_or_insert(Hunk {
                    start: position,
                    end: position,
                    lines: Vec::new(),
                })
                .lines
                .push(side[j]);
            }
        }
    }
    out.extend(open);
    out
}

/// The base lines `start..end` with `hunks` (all inside that stretch) applied.
fn rebuild<'a>(base: &[&'a str], start: usize, end: usize, hunks: &[&Hunk<'a>]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut position = start;
    for hunk in hunks {
        out.extend_from_slice(&base[position..hunk.start]);
        out.extend_from_slice(&hunk.lines);
        position = hunk.end;
    }
    out.extend_from_slice(&base[position..end]);
    out
}

/// A text merge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextMerge {
    /// The merged text; with conflict markers when `conflicts` is not zero.
    pub text: String,
    /// The stretches both sides changed differently.
    pub conflicts: usize,
}

/// Merges the changes `ours` and `theirs` made to `base`.
pub fn merge_text(base: &str, ours: &str, theirs: &str) -> TextMerge {
    let base_lines = lines(base);
    let our_hunks = hunks(&base_lines, &lines(ours));
    let their_hunks = hunks(&base_lines, &lines(theirs));
    let mut out = String::new();
    let mut conflicts = 0;
    let mut position = 0;
    let (mut i, mut j) = (0, 0);
    loop {
        let start = match (our_hunks.get(i), their_hunks.get(j)) {
            (None, None) => break,
            (Some(a), None) => a.start,
            (None, Some(b)) => b.start,
            (Some(a), Some(b)) => a.start.min(b.start),
        };
        // A group: the hunks of both sides that overlap or touch each other.
        let mut end = start;
        let mut ours_in: Vec<&Hunk<'_>> = Vec::new();
        let mut theirs_in: Vec<&Hunk<'_>> = Vec::new();
        loop {
            if let Some(hunk) = our_hunks.get(i).filter(|hunk| hunk.start <= end) {
                end = end.max(hunk.end);
                ours_in.push(hunk);
                i += 1;
            } else if let Some(hunk) = their_hunks.get(j).filter(|hunk| hunk.start <= end) {
                end = end.max(hunk.end);
                theirs_in.push(hunk);
                j += 1;
            } else {
                break;
            }
        }
        for line in &base_lines[position..start] {
            out.push_str(line);
        }
        let our_lines = rebuild(&base_lines, start, end, &ours_in);
        let their_lines = rebuild(&base_lines, start, end, &theirs_in);
        if theirs_in.is_empty() || our_lines == their_lines {
            for line in &our_lines {
                out.push_str(line);
            }
        } else if ours_in.is_empty() {
            for line in &their_lines {
                out.push_str(line);
            }
        } else {
            conflicts += 1;
            push_line(&mut out, MARKER_OURS);
            for line in &our_lines {
                out.push_str(line);
            }
            push_line(&mut out, MARKER_SPLIT);
            for line in &their_lines {
                out.push_str(line);
            }
            push_line(&mut out, MARKER_THEIRS);
        }
        position = end;
    }
    for line in &base_lines[position..] {
        out.push_str(line);
    }
    TextMerge {
        text: out,
        conflicts,
    }
}

/// Appends `line` on a line of its own.
fn push_line(out: &mut String, line: &str) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(line);
    out.push('\n');
}

/// Whether `text` still holds conflict markers.
pub fn has_markers(text: &str) -> bool {
    text.lines()
        .any(|line| line.starts_with(MARKER_OURS) || line.starts_with(MARKER_THEIRS))
}

/// Why a file could not be merged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "kebab-case")]
pub enum ConflictKind {
    /// Both changed the same lines differently, or the file is not text.
    BothChanged,
    /// Both added a file at this path with different contents.
    BothAdded,
    /// This computer deleted the file, the other side changed it.
    DeletedHere,
    /// The other side deleted the file, this computer changed it.
    DeletedThere,
}

/// A file both sides changed in ways that cannot be combined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileConflict {
    /// The path relative to the folder.
    pub path: String,
    /// What happened.
    pub kind: ConflictKind,
    /// The version both started from.
    pub base: Option<File>,
    /// This computer's version; `None` when deleted.
    pub ours: Option<File>,
    /// The other side's version; `None` when deleted.
    pub theirs: Option<File>,
    /// For text both changed: the merged text with conflict markers around the lines that
    /// conflict, for editing by hand.
    pub marked: Option<String>,
}

/// The merge of two trees.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TreeMerge {
    /// The merged files; conflicting files hold this computer's version.
    pub tree: Tree,
    /// The files that need a decision, by path.
    pub conflicts: Vec<FileConflict>,
}

/// Merges the changes `ours` and `theirs` made to `base`, file by file.
pub fn merge_trees(base: &Tree, ours: &Tree, theirs: &Tree) -> TreeMerge {
    let paths: BTreeSet<&String> = base
        .keys()
        .chain(ours.keys())
        .chain(theirs.keys())
        .collect();
    let mut merge = TreeMerge::default();
    for path in paths {
        let (b, o, t) = (base.get(path), ours.get(path), theirs.get(path));
        let chosen = if o == t || t == b {
            o.cloned()
        } else if o == b {
            t.cloned()
        } else {
            let kind = match (b, o, t) {
                (Some(_), None, Some(_)) => Some(ConflictKind::DeletedHere),
                (Some(_), Some(_), None) => Some(ConflictKind::DeletedThere),
                _ => None,
            };
            let texts = (
                b.map_or(Some(""), File::as_text),
                o.and_then(File::as_text),
                t.and_then(File::as_text),
            );
            match (kind, texts) {
                (None, (Some(base_text), Some(our_text), Some(their_text))) => {
                    let merged = merge_text(base_text, our_text, their_text);
                    let executable = o.is_some_and(|file| file.executable)
                        || t.is_some_and(|file| file.executable);
                    if merged.conflicts == 0 {
                        Some(File {
                            bytes: merged.text.into_bytes(),
                            executable,
                        })
                    } else {
                        merge.conflicts.push(FileConflict {
                            path: path.clone(),
                            kind: if b.is_some() {
                                ConflictKind::BothChanged
                            } else {
                                ConflictKind::BothAdded
                            },
                            base: b.cloned(),
                            ours: o.cloned(),
                            theirs: t.cloned(),
                            marked: Some(merged.text),
                        });
                        o.cloned()
                    }
                }
                (kind, _) => {
                    merge.conflicts.push(FileConflict {
                        path: path.clone(),
                        kind: kind.unwrap_or(if b.is_some() {
                            ConflictKind::BothChanged
                        } else {
                            ConflictKind::BothAdded
                        }),
                        base: b.cloned(),
                        ours: o.cloned(),
                        theirs: t.cloned(),
                        marked: None,
                    });
                    o.cloned()
                }
            }
        };
        if let Some(file) = chosen {
            merge.tree.insert(path.clone(), file);
        }
    }
    merge
}

/// How the user decided a conflict.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", tag = "kind", content = "text")]
pub enum Resolution {
    /// Keep this computer's version (or its deletion).
    Ours,
    /// Take the other side's version (or its deletion).
    Theirs,
    /// Use this text, edited by hand; it must not hold conflict markers.
    Edited(String),
}

/// Why a resolution was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ResolveError {
    /// No conflict is at this path.
    #[error("{0} has no conflict")]
    NotAConflict(String),
    /// The edited text still holds conflict markers.
    #[error("{0} still has conflict markers; remove them or pick a version")]
    Markers(String),
    /// A conflict was left without a decision.
    #[error("{0} still needs a decision")]
    Undecided(String),
}

impl TreeMerge {
    /// The tree with every conflict decided by `decide`.
    ///
    /// # Errors
    ///
    /// Fails when a conflict has no decision, an edited text still holds conflict markers,
    /// or a decision names a file without a conflict.
    pub fn resolve(
        &self,
        decisions: &std::collections::BTreeMap<String, Resolution>,
    ) -> Result<Tree, ResolveError> {
        if let Some(path) = decisions.keys().find(|path| {
            !self
                .conflicts
                .iter()
                .any(|conflict| &conflict.path == *path)
        }) {
            return Err(ResolveError::NotAConflict(path.clone()));
        }
        let mut tree = self.tree.clone();
        for conflict in &self.conflicts {
            let chosen = match decisions.get(&conflict.path) {
                None => return Err(ResolveError::Undecided(conflict.path.clone())),
                Some(Resolution::Ours) => conflict.ours.clone(),
                Some(Resolution::Theirs) => conflict.theirs.clone(),
                Some(Resolution::Edited(text)) => {
                    if has_markers(text) {
                        return Err(ResolveError::Markers(conflict.path.clone()));
                    }
                    Some(File {
                        bytes: text.clone().into_bytes(),
                        executable: conflict
                            .ours
                            .as_ref()
                            .or(conflict.theirs.as_ref())
                            .is_some_and(|file| file.executable),
                    })
                }
            };
            match chosen {
                Some(file) => tree.insert(conflict.path.clone(), file),
                None => tree.remove(&conflict.path),
            };
        }
        Ok(tree)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    const BASE: &str = "[bar]\nwidth = 600\n\n[clipboard]\nenabled = true\nlimit = 100\n";

    #[test]
    fn changes_to_different_lines_are_combined() {
        let ours = BASE.replace("width = 600", "width = 700");
        let theirs = BASE.replace("limit = 100", "limit = 500");
        let merged = merge_text(BASE, &ours, &theirs);
        assert_eq!(merged.conflicts, 0);
        assert_eq!(
            merged.text,
            "[bar]\nwidth = 700\n\n[clipboard]\nenabled = true\nlimit = 500\n"
        );
    }

    #[test]
    fn the_same_change_on_both_sides_is_no_conflict() {
        let both = BASE.replace("enabled = true", "enabled = false");
        assert_eq!(merge_text(BASE, &both, &both).text, both);
        let ours = format!("{BASE}[x]\n");
        assert_eq!(merge_text(BASE, &ours, BASE).text, ours);
        assert_eq!(merge_text(BASE, BASE, &ours).text, ours);
    }

    #[test]
    fn changes_to_the_same_lines_conflict_with_markers() {
        let ours = BASE.replace("width = 600", "width = 700");
        let theirs = BASE.replace("width = 600", "width = 800");
        let merged = merge_text(BASE, &ours, &theirs);
        assert_eq!(merged.conflicts, 1);
        assert_eq!(
            merged.text,
            format!(
                "[bar]\n{MARKER_OURS}\nwidth = 700\n{MARKER_SPLIT}\nwidth = 800\n{MARKER_THEIRS}\n\n[clipboard]\nenabled = true\nlimit = 100\n"
            )
        );
        assert!(has_markers(&merged.text));
    }

    #[test]
    fn insertions_at_the_same_place_conflict_unless_equal() {
        let ours = format!("{BASE}[a]\n");
        let theirs = format!("{BASE}[b]\n");
        let merged = merge_text(BASE, &ours, &theirs);
        assert_eq!(merged.conflicts, 1);
        // Appends at the end of a file without a final line break stay on their lines.
        let merged = merge_text("a", "a\nb", "a\nc");
        assert_eq!(merged.conflicts, 1);
        assert!(merged.text.contains(&format!("{MARKER_SPLIT}\n")));
    }

    #[test]
    fn adjacent_changes_conflict_like_git() {
        let base = "a\nb\nc\n";
        let merged = merge_text(base, "A\nb\nc\n", "a\nB\nc\n");
        assert_eq!(merged.conflicts, 1);
        let merged = merge_text(base, "A\nb\nc\n", "a\nb\nC\n");
        assert_eq!(merged.conflicts, 0);
        assert_eq!(merged.text, "A\nb\nC\n");
    }

    fn tree(files: &[(&str, &str)]) -> Tree {
        files
            .iter()
            .map(|(path, text)| ((*path).to_owned(), File::text(*text)))
            .collect()
    }

    #[test]
    fn trees_merge_file_by_file() {
        let base = tree(&[("a", "1\n"), ("b", "1\n"), ("c", "1\n"), ("d", "x\n")]);
        let ours = tree(&[("a", "2\n"), ("b", "1\n"), ("d", "x\n"), ("new", "n\n")]);
        let theirs = tree(&[("a", "2\n"), ("b", "3\n"), ("c", "1\n"), ("theirs", "t\n")]);
        let merge = merge_trees(&base, &ours, &theirs);
        assert!(merge.conflicts.is_empty(), "{:?}", merge.conflicts);
        // a: same change; b: theirs; c: deleted here; d: deleted there; both additions.
        assert_eq!(
            merge.tree,
            tree(&[
                ("a", "2\n"),
                ("b", "3\n"),
                ("new", "n\n"),
                ("theirs", "t\n")
            ])
        );
    }

    #[test]
    fn conflicts_keep_ours_until_resolved() {
        let base = tree(&[("s", "w = 1\n"), ("gone", "1\n"), ("kept", "1\n")]);
        let ours = tree(&[("s", "w = 2\n"), ("kept", "2\n"), ("add", "ours\n")]);
        let theirs = tree(&[("s", "w = 3\n"), ("gone", "3\n"), ("add", "theirs\n")]);
        let merge = merge_trees(&base, &ours, &theirs);
        let kinds: Vec<_> = merge
            .conflicts
            .iter()
            .map(|conflict| (conflict.path.as_str(), conflict.kind))
            .collect();
        assert_eq!(
            kinds,
            [
                ("add", ConflictKind::BothAdded),
                ("gone", ConflictKind::DeletedHere),
                ("kept", ConflictKind::DeletedThere),
                ("s", ConflictKind::BothChanged),
            ]
        );
        assert_eq!(merge.tree["s"], File::text("w = 2\n"));
        assert!(!merge.tree.contains_key("gone"));

        let mut decisions = BTreeMap::new();
        decisions.insert("s".to_owned(), Resolution::Theirs);
        decisions.insert("gone".to_owned(), Resolution::Ours);
        decisions.insert("kept".to_owned(), Resolution::Theirs);
        assert_eq!(
            merge.resolve(&decisions),
            Err(ResolveError::Undecided("add".into()))
        );
        decisions.insert(
            "add".to_owned(),
            Resolution::Edited(merge.conflicts[0].marked.clone().expect("text")),
        );
        assert_eq!(
            merge.resolve(&decisions),
            Err(ResolveError::Markers("add".into()))
        );
        decisions.insert("add".to_owned(), Resolution::Edited("both\n".into()));
        let resolved = merge.resolve(&decisions).expect("resolved");
        assert_eq!(resolved, tree(&[("add", "both\n"), ("s", "w = 3\n")]));
        decisions.insert("other".to_owned(), Resolution::Ours);
        assert_eq!(
            merge.resolve(&decisions),
            Err(ResolveError::NotAConflict("other".into()))
        );
    }

    #[test]
    fn binary_files_conflict_without_markers() {
        let file = |bytes: &[u8]| File {
            bytes: bytes.to_vec(),
            executable: false,
        };
        let base: Tree = [("b".to_owned(), file(&[0xff, 0]))].into();
        let ours: Tree = [("b".to_owned(), file(&[0xff, 1]))].into();
        let theirs: Tree = [("b".to_owned(), file(&[0xff, 2]))].into();
        let merge = merge_trees(&base, &ours, &theirs);
        assert_eq!(merge.conflicts.len(), 1);
        assert_eq!(merge.conflicts[0].marked, None);
    }
}
