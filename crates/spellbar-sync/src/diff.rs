//! What changes between two sets of files, file by file and line by line, for previews.

use serde::Serialize;

use crate::tree::{File, Tree};

/// Larger line diffs than this (lines of one side times lines of the other, after the
/// common start and end are taken off) are shown as a whole replacement.
const MAX_CELLS: usize = 4_000_000;
/// Lines of unchanged text around each change in a preview.
const CONTEXT: usize = 2;
/// A preview stops after this many lines.
const MAX_PREVIEW_LINES: usize = 400;

/// One step of a line diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// Line `.0` of the old text is line `.1` of the new one.
    Equal(usize, usize),
    /// Line `.0` of the old text is gone.
    Delete(usize),
    /// Line `.0` of the new text is new.
    Insert(usize),
}

/// The steps from `old` to `new`: a longest common subsequence of lines, with deletions
/// before insertions in each changed stretch.
pub fn line_ops<T: PartialEq>(old: &[T], new: &[T]) -> Vec<Op> {
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let a = &old[prefix..old.len() - suffix];
    let b = &new[prefix..new.len() - suffix];
    let mut ops: Vec<Op> = (0..prefix).map(|index| Op::Equal(index, index)).collect();

    if a.len().saturating_mul(b.len()) > MAX_CELLS {
        ops.extend((0..a.len()).map(|index| Op::Delete(prefix + index)));
        ops.extend((0..b.len()).map(|index| Op::Insert(prefix + index)));
    } else {
        // lengths[i][j]: the longest common subsequence of a[i..] and b[j..].
        let width = b.len() + 1;
        let mut lengths = vec![0_u32; (a.len() + 1) * width];
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                lengths[i * width + j] = if a[i] == b[j] {
                    lengths[(i + 1) * width + j + 1] + 1
                } else {
                    lengths[(i + 1) * width + j].max(lengths[i * width + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        let mut deleted = Vec::new();
        let mut inserted = Vec::new();
        let flush = |ops: &mut Vec<Op>, deleted: &mut Vec<Op>, inserted: &mut Vec<Op>| {
            ops.append(deleted);
            ops.append(inserted);
        };
        while i < a.len() || j < b.len() {
            if i < a.len() && j < b.len() && a[i] == b[j] {
                flush(&mut ops, &mut deleted, &mut inserted);
                ops.push(Op::Equal(prefix + i, prefix + j));
                i += 1;
                j += 1;
            } else if j < b.len()
                && (i == a.len() || lengths[i * width + j + 1] >= lengths[(i + 1) * width + j])
            {
                inserted.push(Op::Insert(prefix + j));
                j += 1;
            } else {
                deleted.push(Op::Delete(prefix + i));
                i += 1;
            }
        }
        flush(&mut ops, &mut deleted, &mut inserted);
    }
    let old_rest = old.len() - suffix;
    let new_rest = new.len() - suffix;
    ops.extend((0..suffix).map(|index| Op::Equal(old_rest + index, new_rest + index)));
    ops
}

/// The lines of `text`, each with its line break.
pub fn lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

/// How a file changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "kebab-case")]
pub enum FileChangeKind {
    /// The file is new.
    Added,
    /// The file is deleted.
    Removed,
    /// The file's contents change.
    Modified,
}

/// One file that changes, with a preview of how.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    /// The path relative to the folder.
    pub path: String,
    /// How it changes.
    pub kind: FileChangeKind,
    /// Lines added.
    pub added: u32,
    /// Lines removed.
    pub removed: u32,
    /// The changed lines with a little context, `+`/`-`/` ` first on each line and `@@`
    /// lines between stretches; `None` for files that are not text.
    pub preview: Option<String>,
}

/// The files that differ between `from` and `to`, by path.
pub fn changes(from: &Tree, to: &Tree) -> Vec<FileChange> {
    let mut out = Vec::new();
    let empty = File::text("");
    for (path, old) in from {
        match to.get(path) {
            None => out.push(change(path, FileChangeKind::Removed, old, &empty)),
            Some(new) if new != old => out.push(change(path, FileChangeKind::Modified, old, new)),
            Some(_) => {}
        }
    }
    for (path, new) in to {
        if !from.contains_key(path) {
            out.push(change(path, FileChangeKind::Added, &empty, new));
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

fn change(path: &str, kind: FileChangeKind, old: &File, new: &File) -> FileChange {
    let (Some(old), Some(new)) = (old.as_text(), new.as_text()) else {
        return FileChange {
            path: path.to_owned(),
            kind,
            added: 0,
            removed: 0,
            preview: None,
        };
    };
    let (preview, added, removed) = unified(old, new);
    FileChange {
        path: path.to_owned(),
        kind,
        added,
        removed,
        preview: Some(preview),
    }
}

/// A preview of the change from `old` to `new` and the lines added and removed.
pub fn unified(old: &str, new: &str) -> (String, u32, u32) {
    let a = lines(old);
    let b = lines(new);
    let ops = line_ops(&a, &b);
    let added = ops.iter().filter(|op| matches!(op, Op::Insert(_))).count();
    let removed = ops.iter().filter(|op| matches!(op, Op::Delete(_))).count();
    // Which ops to show: the changes and CONTEXT equal lines around them.
    let changed: Vec<bool> = ops.iter().map(|op| !matches!(op, Op::Equal(..))).collect();
    let shown: Vec<bool> = (0..ops.len())
        .map(|index| {
            let from = index.saturating_sub(CONTEXT);
            let to = (index + CONTEXT + 1).min(ops.len());
            changed[from..to].iter().any(|&changed| changed)
        })
        .collect();
    let mut out = String::new();
    let mut count = 0;
    let mut gap = false;
    for (index, op) in ops.iter().enumerate() {
        if !shown[index] {
            gap = true;
            continue;
        }
        if count >= MAX_PREVIEW_LINES {
            out.push_str("@@ …\n");
            break;
        }
        if gap || (count == 0 && index > 0) {
            out.push_str("@@\n");
            gap = false;
        }
        let (sign, line) = match *op {
            Op::Equal(i, _) => (' ', a[i]),
            Op::Delete(i) => ('-', a[i]),
            Op::Insert(j) => ('+', b[j]),
        };
        out.push(sign);
        out.push_str(line.strip_suffix('\n').unwrap_or(line));
        out.push('\n');
        count += 1;
    }
    (
        out,
        u32::try_from(added).unwrap_or(u32::MAX),
        u32::try_from(removed).unwrap_or(u32::MAX),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(old: &[&str], new: &[&str], ops: &[Op]) -> Vec<String> {
        ops.iter()
            .filter_map(|op| match *op {
                Op::Equal(i, _) => Some(old[i].to_owned()),
                Op::Insert(j) => Some(new[j].to_owned()),
                Op::Delete(_) => None,
            })
            .collect()
    }

    #[test]
    fn line_ops_rebuild_the_new_text() {
        let old = ["a", "b", "c", "d", "e"];
        let new = ["a", "x", "c", "e", "f"];
        let ops = line_ops(&old, &new);
        assert_eq!(apply(&old, &new, &ops), new);
        let equal = ops.iter().filter(|op| matches!(op, Op::Equal(..))).count();
        assert_eq!(equal, 3);
        assert_eq!(line_ops::<&str>(&[], &[]), []);
        assert_eq!(line_ops(&["a"], &[]), [Op::Delete(0)]);
    }

    #[test]
    fn changes_list_files_with_previews() {
        let mut from = Tree::new();
        from.insert("a.toml".into(), File::text("one\ntwo\nthree\n"));
        from.insert("gone.toml".into(), File::text("x\n"));
        let mut to = Tree::new();
        to.insert("a.toml".into(), File::text("one\n2\nthree\n"));
        to.insert("new.toml".into(), File::text("y\n"));
        let list = changes(&from, &to);
        let kinds: Vec<_> = list.iter().map(|c| (c.path.as_str(), c.kind)).collect();
        assert_eq!(
            kinds,
            [
                ("a.toml", FileChangeKind::Modified),
                ("gone.toml", FileChangeKind::Removed),
                ("new.toml", FileChangeKind::Added),
            ]
        );
        assert_eq!(list[0].preview.as_deref(), Some(" one\n-two\n+2\n three\n"));
        assert_eq!((list[0].added, list[0].removed), (1, 1));
    }

    #[test]
    fn previews_skip_unchanged_stretches() {
        let old: String = (0..20).map(|n| n.to_string() + "\n").collect();
        let new = old.replace("10\n", "ten\n");
        let (preview, _, _) = unified(&old, &new);
        assert_eq!(preview, "@@\n 8\n 9\n-10\n+ten\n 11\n 12\n");
    }
}
