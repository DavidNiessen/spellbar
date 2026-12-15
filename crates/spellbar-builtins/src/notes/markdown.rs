//! What notes read from their Markdown: the title, an excerpt, the tasks, and the HTML and
//! plain text that export and copy write.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd, html};

/// Longest excerpt, in characters.
const EXCERPT_CHARS: usize = 140;

/// The Markdown extensions notes use: tables, task lists, strikethrough and footnotes.
fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
}

/// The note's title: its first line of text without Markdown marks (`# Groceries` gives
/// `Groceries`), or `None` when it has no text.
pub fn title(text: &str) -> Option<String> {
    text.lines()
        .map(strip_line)
        .find(|line| !line.is_empty())
        .map(|line| truncate(&line, 120))
}

/// The text after the title line, on one line, for lists.
pub fn excerpt(text: &str) -> String {
    let mut lines = text.lines().map(strip_line).filter(|line| !line.is_empty());
    lines.next();
    let joined = lines.collect::<Vec<_>>().join(" · ");
    truncate(&joined, EXCERPT_CHARS)
}

/// A line without its block marks (headings, quotes, list bullets, task boxes) and inline
/// emphasis, trimmed.
pub(crate) fn strip_line(line: &str) -> String {
    let mut rest = line.trim();
    rest = rest.trim_start_matches('#').trim_start();
    rest = rest.trim_start_matches('>').trim_start();
    if let Some(task) = task_marker(rest) {
        rest = &rest[task.len..];
    } else if let Some(after) = rest
        .strip_prefix("- ")
        .or_else(|| rest.strip_prefix("* "))
        .or_else(|| rest.strip_prefix("+ "))
    {
        rest = after;
    }
    if rest
        .chars()
        .all(|c| matches!(c, '-' | '=' | '*' | '_' | '`' | '~' | ' '))
    {
        return String::new();
    }
    without_link_targets(rest)
        .chars()
        .filter(|c| !matches!(c, '*' | '_' | '`' | '~'))
        .collect::<String>()
        .trim()
        .to_owned()
}

/// `text` with links and images (`[text](url)`, `![alt](src)`) reduced to their text.
fn without_link_targets(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let label_and_more = &rest[open + 1..];
        let target = label_and_more.find("](").and_then(|close| {
            label_and_more[close + 2..]
                .find(')')
                .map(|end| (close, close + 2 + end + 1))
        });
        let Some((close, after)) = target else {
            out.push_str(&rest[..=open]);
            rest = label_and_more;
            continue;
        };
        let before = &rest[..open];
        out.push_str(before.strip_suffix('!').unwrap_or(before));
        out.push_str(&label_and_more[..close]);
        rest = &label_and_more[after..];
    }
    out.push_str(rest);
    out
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(max - 1).collect();
    cut.truncate(cut.trim_end().len());
    cut.push('…');
    cut
}

/// A task's marker at the start of a (trimmed) line: `- [ ] `, `* [x] `, `1. [X] `.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TaskMarker {
    /// Bytes from the start of the line to the task's text.
    len: usize,
    /// Byte offset of the box's inside (` ` or `x`).
    check: usize,
    done: bool,
}

fn task_marker(line: &str) -> Option<TaskMarker> {
    let bytes = line.as_bytes();
    let mut i = 0;
    if matches!(bytes.first(), Some(b'-' | b'*' | b'+')) {
        i = 1;
    } else {
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == 0 || i > 9 || !matches!(bytes.get(i), Some(b'.' | b')')) {
            return None;
        }
        i += 1;
    }
    if bytes.get(i) != Some(&b' ') {
        return None;
    }
    i += 1;
    if bytes.get(i) != Some(&b'[') || bytes.get(i + 2) != Some(&b']') {
        return None;
    }
    let done = match bytes.get(i + 1) {
        Some(b' ') => false,
        Some(b'x' | b'X') => true,
        _ => return None,
    };
    let end = i + 3;
    if end < bytes.len() && bytes[end] != b' ' {
        return None;
    }
    Some(TaskMarker {
        len: (end + 1).min(bytes.len()),
        check: i + 1,
        done,
    })
}

/// Done and total tasks (`- [x]` and `- [ ]` lines) outside code blocks.
pub fn tasks(text: &str) -> (u32, u32) {
    let mut done = 0;
    let mut total = 0;
    for line in content_lines(text) {
        if let Some(task) = task_marker(line.trim_start()) {
            total += 1;
            if task.done {
                done += 1;
            }
        }
    }
    (done, total)
}

/// The lines outside fenced code blocks.
fn content_lines(text: &str) -> impl Iterator<Item = &str> {
    let mut fence: Option<&str> = None;
    text.lines().filter(move |line| {
        let trimmed = line.trim_start();
        let marker = if trimmed.starts_with("```") {
            Some("```")
        } else if trimmed.starts_with("~~~") {
            Some("~~~")
        } else {
            None
        };
        match (fence, marker) {
            (None, Some(marker)) => {
                fence = Some(marker);
                false
            }
            (Some(open), Some(marker)) if open == marker => {
                fence = None;
                false
            }
            (Some(_), _) => false,
            (None, None) => true,
        }
    })
}

/// `text` with the task on line `line` (counted from 0) ticked or unticked; `None` when that
/// line holds no task.
pub fn toggle_task(text: &str, line: usize) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut toggled = false;
    for (index, piece) in text.split_inclusive('\n').enumerate() {
        if index == line {
            let indent = piece.len() - piece.trim_start().len();
            let task = task_marker(piece.trim_start())?;
            let at = indent + task.check;
            out.push_str(&piece[..at]);
            out.push(if task.done { ' ' } else { 'x' });
            out.push_str(&piece[at + 1..]);
            toggled = true;
        } else {
            out.push_str(piece);
        }
    }
    toggled.then_some(out)
}

/// The note as an HTML fragment, for copying into mail and documents and for export.
pub fn to_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3 / 2);
    html::push_html(&mut out, Parser::new_ext(text, options()));
    out
}

/// The note as a stand-alone HTML document titled `title`.
pub fn to_html_document(title: &str, text: &str) -> String {
    format!(
        "<!doctype html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<title>{}</title>\n\
         </head>\n<body>\n{}</body>\n</html>\n",
        escape(title),
        to_html(text)
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The note as plain text: the words without Markdown marks, list items with bullets,
/// tasks with boxes (`☐`, `☑`), paragraphs apart.
pub fn to_plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut lists: Vec<Option<u64>> = Vec::new();
    for event in Parser::new_ext(text, options()) {
        match event {
            Event::Start(Tag::List(start)) => {
                if !lists.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                lists.push(start);
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
                if lists.is_empty() {
                    out.push('\n');
                }
            }
            Event::Start(Tag::Item) => {
                let depth = lists.len().saturating_sub(1);
                out.push_str(&"  ".repeat(depth));
                match lists.last_mut() {
                    Some(Some(number)) => {
                        out.push_str(&number.to_string());
                        out.push_str(". ");
                        *number += 1;
                    }
                    _ => out.push_str("• "),
                }
            }
            Event::TaskListMarker(done) => {
                // The bullet goes; the box takes its place.
                if out.ends_with("• ") {
                    out.truncate(out.len() - "• ".len());
                }
                out.push_str(if done { "☑ " } else { "☐ " });
            }
            Event::End(TagEnd::Item) => {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            Event::End(TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::CodeBlock) => {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                if lists.is_empty() {
                    out.push('\n');
                }
            }
            Event::End(TagEnd::TableCell) => out.push('\t'),
            Event::End(TagEnd::TableRow | TagEnd::TableHead) => {
                if out.ends_with('\t') {
                    out.pop();
                }
                out.push('\n');
            }
            Event::Text(text) | Event::Code(text) => out.push_str(&text),
            Event::SoftBreak | Event::HardBreak => out.push('\n'),
            Event::Rule => out.push_str("———\n\n"),
            _ => {}
        }
    }
    let trimmed = out.trim_end();
    let mut plain = trimmed.to_owned();
    plain.push('\n');
    if trimmed.is_empty() {
        return String::new();
    }
    plain
}

/// Words in the note, as a reader counts them: the text without Markdown marks, list
/// numbers, task boxes, link addresses or the info strings of code fences; a word holds a
/// letter or a digit. The note window's footer counts the same way (`countWords` in the
/// desktop app's `notes/markdown.ts`), so it agrees with Search Notes.
pub fn word_count(text: &str) -> usize {
    let mut plain = String::with_capacity(text.len());
    for event in Parser::new_ext(text, options()) {
        match event {
            Event::Text(text) | Event::Code(text) => plain.push_str(&text),
            // Inline marks join what they wrap: `foo**bar**` is one word.
            Event::Start(
                Tag::Emphasis
                | Tag::Strong
                | Tag::Strikethrough
                | Tag::Link { .. }
                | Tag::Image { .. },
            )
            | Event::End(
                TagEnd::Emphasis
                | TagEnd::Strong
                | TagEnd::Strikethrough
                | TagEnd::Link
                | TagEnd::Image,
            ) => {}
            _ => plain.push(' '),
        }
    }
    plain
        .split_whitespace()
        .filter(|word| word.chars().any(char::is_alphanumeric))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_come_from_the_first_line_of_text() {
        assert_eq!(title("# Groceries\n- milk"), Some("Groceries".into()));
        assert_eq!(title("\n\n  **Bold** idea\n"), Some("Bold idea".into()));
        assert_eq!(title("- [ ] call mum\n"), Some("call mum".into()));
        assert_eq!(title("---\n\n"), None);
        assert_eq!(title(""), None);
    }

    #[test]
    fn excerpts_skip_the_title() {
        assert_eq!(
            excerpt("# Trip\n\nPack *bags*\n- passport\n"),
            "Pack bags · passport"
        );
        assert_eq!(excerpt("Only a title"), "");
        assert_eq!(
            excerpt("# Ideas\nA [scratchpad](https://example.com) and ![a cat](cat.png) [x] [y](z"),
            "A scratchpad and a cat [x] [y](z"
        );
        let long = format!("# T\n{}", "word ".repeat(100));
        assert!(excerpt(&long).chars().count() <= EXCERPT_CHARS);
        assert!(excerpt(&long).ends_with('…'));
    }

    #[test]
    fn tasks_are_counted_outside_code() {
        let text = "- [x] one\n- [ ] two\n  * [X] nested\n1. [ ] numbered\n```\n- [ ] code\n```\n- [] not\n-[ ] not\n";
        assert_eq!(tasks(text), (2, 4));
    }

    #[test]
    fn toggling_ticks_and_unticks_one_line() {
        let text = "# Today\n- [ ] write\n  - [x] read\nplain\n";
        assert_eq!(
            toggle_task(text, 1).as_deref(),
            Some("# Today\n- [x] write\n  - [x] read\nplain\n")
        );
        assert_eq!(
            toggle_task(text, 2).as_deref(),
            Some("# Today\n- [ ] write\n  - [ ] read\nplain\n")
        );
        assert_eq!(toggle_task(text, 3), None);
        assert_eq!(toggle_task(text, 9), None);
        assert_eq!(toggle_task("- [ ]", 0).as_deref(), Some("- [x]"));
    }

    #[test]
    fn html_has_task_boxes_and_tables() {
        let html = to_html("# Hi\n\n- [x] done\n\n| a | b |\n|---|---|\n| 1 | 2 |\n");
        assert!(html.contains("<h1>Hi</h1>"));
        assert!(html.contains("checked"));
        assert!(html.contains("<table>"));
        let document = to_html_document("A <b>", "text");
        assert!(document.contains("<title>A &lt;b&gt;</title>"));
        assert!(document.contains("<p>text</p>"));
    }

    #[test]
    fn plain_text_keeps_structure_without_marks() {
        let plain = to_plain(
            "# Plan\n\nSome **bold** `code`.\n\n- [ ] a\n- [x] b\n- c\n\n1. one\n2. two\n",
        );
        assert_eq!(
            plain,
            "Plan\n\nSome bold code.\n\n☐ a\n☑ b\n• c\n\n1. one\n2. two\n"
        );
        assert_eq!(to_plain(""), "");
        assert_eq!(word_count("# Plan\n\n- [ ] buy milk"), 3);
    }

    /// The same cases as the note window's `countWords` test: the footer and Search Notes
    /// agree.
    #[test]
    fn words_are_counted_like_the_note_window_does() {
        for (text, words) in [
            ("# Plan\n\n- [ ] buy milk", 3),
            ("1. first\n2. second\n10) tenth", 3),
            ("- [x] well-known snake_case words", 3),
            (
                "See [the docs](https://example.com/a/b) and ![a cat](cat.png)",
                6,
            ),
            ("> quoted *em*phasis and `inline code`", 5),
            ("```rust\nfn main() {}\n```", 2),
            ("Visit <https://example.com> now", 3),
            ("| a | b |\n|---|---|\n| 1 | 2 |", 4),
            ("---\n\n***", 0),
            ("# Hello **big** world - ok", 4),
        ] {
            assert_eq!(word_count(text), words, "{text:?}");
        }
    }
}
