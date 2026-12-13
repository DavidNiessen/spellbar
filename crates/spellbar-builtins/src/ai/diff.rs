//! A word-level comparison of the selected text and the model's rewrite, as Markdown: removed
//! words struck through, added words in bold, so the change can be reviewed before it
//! replaces the selection (AI-4).

/// Longest texts compared, in words each; longer ones get no comparison.
const MAX_WORDS: usize = 3000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change<'a> {
    Same(&'a str),
    Removed(&'a str),
    Added(&'a str),
}

/// Words and the whitespace between them, kept as their own pieces.
fn pieces(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut in_space = None;
    for (index, ch) in text.char_indices() {
        let space = ch.is_whitespace();
        if in_space.is_some_and(|was| was != space) {
            out.push(&text[start..index]);
            start = index;
        }
        in_space = Some(space);
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

fn changes<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<Change<'a>> {
    // Longest common subsequence, by dynamic programming from the end.
    let (n, m) = (old.len(), new.len());
    let mut table = vec![0u32; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            table[at(i, j)] = if old[i] == new[j] {
                table[at(i + 1, j + 1)] + 1
            } else {
                table[at(i + 1, j)].max(table[at(i, j + 1)])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < n && j < m {
        if old[i] == new[j] {
            out.push(Change::Same(old[i]));
            i += 1;
            j += 1;
        } else if table[at(i + 1, j)] >= table[at(i, j + 1)] {
            out.push(Change::Removed(old[i]));
            i += 1;
        } else {
            out.push(Change::Added(new[j]));
            j += 1;
        }
    }
    out.extend(old[i..].iter().map(|piece| Change::Removed(piece)));
    out.extend(new[j..].iter().map(|piece| Change::Added(piece)));
    out
}

/// Escapes text so Markdown shows it as written.
pub(crate) fn escape_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if matches!(
            ch,
            '\\' | '`'
                | '*'
                | '_'
                | '{'
                | '}'
                | '['
                | ']'
                | '('
                | ')'
                | '#'
                | '+'
                | '-'
                | '.'
                | '!'
                | '|'
                | '~'
                | '<'
                | '>'
        ) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// The changes from `old` to `new` as Markdown, or `None` when the texts are too long to
/// compare, the same, or so different that a comparison would not help.
pub fn markdown(old: &str, new: &str) -> Option<String> {
    let (old_pieces, new_pieces) = (pieces(old.trim()), pieces(new.trim()));
    if old_pieces.len() > MAX_WORDS * 2 || new_pieces.len() > MAX_WORDS * 2 {
        return None;
    }
    let changes = changes(&old_pieces, &new_pieces);
    let same_words = changes
        .iter()
        .filter(|change| matches!(change, Change::Same(piece) if !piece.trim().is_empty()))
        .count();
    let words = old_pieces.iter().filter(|p| !p.trim().is_empty()).count();
    if same_words == words && words == new_pieces.iter().filter(|p| !p.trim().is_empty()).count() {
        return None;
    }
    // Under a third of the words kept: a rewrite, not an edit.
    if words > 6 && same_words * 3 < words {
        return None;
    }
    let mut out = String::new();
    for change in &changes {
        match change {
            Change::Same(piece) => out.push_str(&escape_space(piece)),
            Change::Removed(piece) if piece.trim().is_empty() => {}
            Change::Added(piece) if piece.trim().is_empty() => out.push_str(&escape_space(piece)),
            Change::Removed(piece) => {
                out.push_str("~~");
                out.push_str(&escape_markdown(piece));
                out.push_str("~~");
            }
            Change::Added(piece) => {
                out.push_str("**");
                out.push_str(&escape_markdown(piece));
                out.push_str("**");
            }
        }
    }
    Some(out)
}

/// Whitespace keeps its line breaks as Markdown line breaks; words are escaped.
fn escape_space(piece: &str) -> String {
    if piece.trim().is_empty() {
        if piece.contains("\n\n") {
            "\n\n".into()
        } else if piece.contains('\n') {
            "  \n".into()
        } else {
            " ".into()
        }
    } else {
        escape_markdown(piece)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_removed_and_added_words() {
        assert_eq!(
            markdown("Their is a speling error.", "There is a spelling error.").as_deref(),
            Some("~~Their~~**There** is a ~~speling~~**spelling** error\\.")
        );
    }

    #[test]
    fn no_comparison_for_equal_or_unrelated_texts() {
        assert_eq!(markdown("Same text.", "Same text."), None);
        assert_eq!(
            markdown(
                "one two three four five six seven",
                "alpha beta gamma delta epsilon zeta eta"
            ),
            None
        );
    }

    #[test]
    fn keeps_line_breaks() {
        let diff = markdown("Hello wrld\n\nBye", "Hello world\n\nBye").expect("diff");
        assert_eq!(diff, "Hello ~~wrld~~**world**\n\nBye");
    }
}
