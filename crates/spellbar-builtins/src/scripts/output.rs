//! What a script prints, made fit to show: decoded as UTF-8, terminal escape sequences
//! (colours, cursor movement, titles) removed, carriage returns applied like a terminal does
//! to progress lines, and bounded in size.

/// The most output kept per run. Older output is dropped from the front, a line at a time.
pub const MAX_OUTPUT_BYTES: usize = 2 * 1024 * 1024;

/// Turns a stream of bytes into clean text. Keeps state between chunks, so a character or an
/// escape sequence split across two reads comes out right.
#[derive(Debug, Default)]
pub struct Cleaner {
    /// The start of a UTF-8 sequence that continues in the next chunk.
    pending: Vec<u8>,
    escape: Escape,
}

/// Where the cleaner is within an escape sequence.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Escape {
    #[default]
    None,
    /// After ESC.
    Start,
    /// In a control sequence (`ESC [`), until its final byte.
    Csi,
    /// In an operating system command or similar string (`ESC ]`, `ESC P`), until BEL or
    /// `ESC \`.
    Command,
    /// After ESC inside a command string, which may end it.
    CommandEnd,
    /// After a character set designation (`ESC (`), which takes one more character.
    Charset,
}

impl Cleaner {
    /// Cleans the next chunk.
    pub fn push(&mut self, bytes: &[u8]) -> String {
        let mut input = std::mem::take(&mut self.pending);
        input.extend_from_slice(bytes);
        // Keep an incomplete character at the end for the next chunk.
        let valid_up_to = match std::str::from_utf8(&input) {
            Err(error) if error.error_len().is_none() => error.valid_up_to(),
            _ => input.len(),
        };
        self.pending = input.split_off(valid_up_to);
        let text = String::from_utf8_lossy(&input);
        self.strip(&text)
    }

    /// Cleans what is left at the end of the stream.
    pub fn finish(&mut self) -> String {
        let rest = std::mem::take(&mut self.pending);
        let text = String::from_utf8_lossy(&rest).into_owned();
        self.strip(&text)
    }

    fn strip(&mut self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        for c in text.chars() {
            self.escape = match (self.escape, c) {
                (Escape::None, '\u{1b}') => Escape::Start,
                (Escape::None, '\u{9b}') | (Escape::Start, '[') => Escape::Csi,
                (Escape::None, c) => {
                    if !c.is_control() || matches!(c, '\n' | '\t' | '\r') {
                        out.push(c);
                    }
                    Escape::None
                }
                (Escape::Command, '\u{1b}') => Escape::CommandEnd,
                (Escape::Command, '\u{7}') | (Escape::CommandEnd, '\\') => Escape::None,
                (Escape::Start, ']' | 'P' | 'X' | '^' | '_')
                | (Escape::Command | Escape::CommandEnd, _) => Escape::Command,
                (Escape::Start, '(' | ')' | '*' | '+' | '#' | '%') => Escape::Charset,
                (Escape::Csi, c) if !('\u{40}'..='\u{7e}').contains(&c) => Escape::Csi,
                _ => Escape::None,
            };
        }
        out
    }
}

/// The output of a run, both streams in the order they arrived, bounded to
/// [`MAX_OUTPUT_BYTES`].
#[derive(Debug, Default)]
pub struct Output {
    text: String,
    /// Bytes dropped from the front.
    dropped: usize,
}

impl Output {
    /// Appends clean text.
    pub fn push(&mut self, text: &str) {
        self.text.push_str(text);
        if self.text.len() > MAX_OUTPUT_BYTES {
            // Drop a quarter at once, at a line break, so this is rare.
            let mut cut = self.text.len() - MAX_OUTPUT_BYTES * 3 / 4;
            cut = self.text[cut..]
                .find('\n')
                .map_or(cut, |offset| cut + offset + 1);
            while !self.text.is_char_boundary(cut) {
                cut += 1;
            }
            self.text.drain(..cut);
            self.dropped += cut;
        }
    }

    /// Everything kept, exactly as it arrived (after escape sequences were removed).
    pub fn raw(&self) -> &str {
        &self.text
    }

    /// Whether older output was dropped.
    pub fn truncated(&self) -> bool {
        self.dropped > 0
    }

    /// Whether nothing was printed.
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
    }

    /// Everything kept, as a terminal would show it.
    pub fn text(&self) -> String {
        apply_carriage_returns(&self.text)
    }

    /// The last `lines` lines, as a terminal would show them, and whether there were more.
    pub fn tail(&self, lines: usize) -> (String, bool) {
        let text = &self.text;
        let mut start = text.len();
        let mut count = 0;
        // Skip a final line break, which ends the last line rather than starting a new one.
        let body = text.strip_suffix('\n').unwrap_or(text);
        for (index, _) in body.rmatch_indices('\n') {
            count += 1;
            if count == lines {
                start = index + 1;
                break;
            }
        }
        if count < lines {
            start = 0;
        }
        (
            apply_carriage_returns(&text[start..]),
            start > 0 || self.truncated(),
        )
    }
}

/// Follows one stream to know its first and last lines with text, for summaries.
#[derive(Debug, Default)]
pub struct Lines {
    first: Option<String>,
    last: Option<String>,
    current: String,
}

impl Lines {
    /// Takes clean text.
    pub fn push(&mut self, text: &str) {
        let mut rest = text;
        while let Some(end) = rest.find('\n') {
            self.current.push_str(&rest[..end]);
            self.complete();
            rest = &rest[end + 1..];
        }
        self.current.push_str(rest);
    }

    /// Ends the stream; a last line without a line break counts too.
    pub fn finish(&mut self) {
        self.complete();
    }

    fn complete(&mut self) {
        let line = std::mem::take(&mut self.current);
        let shown = line.rsplit('\r').find(|part| !part.trim().is_empty());
        if let Some(shown) = shown {
            let shown = shown.trim().to_owned();
            if self.first.is_none() {
                self.first = Some(shown.clone());
            }
            self.last = Some(shown);
        }
    }

    /// The first line with text.
    pub fn first(&self) -> Option<&str> {
        self.first.as_deref()
    }

    /// The last line with text.
    pub fn last(&self) -> Option<&str> {
        self.last.as_deref()
    }
}

/// Each line as a terminal leaves it: text after a carriage return overwrites the line, as
/// progress bars do. A carriage return before a line break (Windows line ends) is dropped.
fn apply_carriage_returns(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let line = line.strip_suffix('\r').unwrap_or(line);
        out.push_str(line.rsplit('\r').next().unwrap_or(line));
    }
    out
}

/// `text` as a Markdown code block, fenced so that no backticks inside can end it.
pub fn code_block(text: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in text.chars() {
        if c == '`' {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    let fence = "`".repeat((longest + 1).max(3));
    let body = text.strip_suffix('\n').unwrap_or(text);
    format!("{fence}text\n{body}\n{fence}")
}

/// Shortens a line to `max` characters with an ellipsis.
pub fn shorten(line: &str, max: usize) -> String {
    if line.chars().count() <= max {
        return line.to_owned();
    }
    let mut short: String = line.chars().take(max.saturating_sub(1)).collect();
    short.push('…');
    short
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_and_terminal_controls_are_removed() {
        let mut cleaner = Cleaner::default();
        let text = cleaner.push(
            b"\x1b[1;31mred\x1b[0m plain \x1b]0;title\x07after \x1b]8;;https://x\x1b\\link\x1b]8;;\x1b\\ \x1b(Bok\x07\x08",
        );
        assert_eq!(text, "red plain after link ok");
    }

    #[test]
    fn sequences_and_characters_may_span_chunks() {
        let mut cleaner = Cleaner::default();
        let bytes = "\x1b[32mgrün\x1b[0m".as_bytes();
        let mut out = String::new();
        for byte in bytes {
            out.push_str(&cleaner.push(std::slice::from_ref(byte)));
        }
        out.push_str(&cleaner.finish());
        assert_eq!(out, "grün");
        // Invalid bytes become replacement characters instead of being lost.
        assert_eq!(Cleaner::default().push(b"a\xffb"), "a\u{fffd}b");
        let mut cut = Cleaner::default();
        assert_eq!(cut.push(&[0xc3]), "");
        assert_eq!(cut.finish(), "\u{fffd}");
    }

    #[test]
    fn carriage_returns_overwrite_like_a_terminal() {
        let mut output = Output::default();
        output.push("10%\r50%\r100%\nwindows line\r\nnext");
        assert_eq!(output.text(), "100%\nwindows line\nnext");
    }

    #[test]
    fn the_tail_keeps_the_last_lines() {
        let mut output = Output::default();
        output.push("a\nb\nc\nd\n");
        assert_eq!(output.tail(2), ("c\nd\n".to_owned(), true));
        assert_eq!(output.tail(4), ("a\nb\nc\nd\n".to_owned(), false));
        assert_eq!(output.tail(10), ("a\nb\nc\nd\n".to_owned(), false));
        let mut open = Output::default();
        open.push("a\nb");
        assert_eq!(open.tail(1), ("b".to_owned(), true));
    }

    #[test]
    fn output_is_bounded_at_line_breaks() {
        let mut output = Output::default();
        let line = format!("{}\n", "x".repeat(1023));
        for _ in 0..(MAX_OUTPUT_BYTES / 1024 + 10) {
            output.push(&line);
        }
        assert!(output.truncated());
        let text = output.text();
        assert!(text.len() <= MAX_OUTPUT_BYTES);
        assert!(text.starts_with('x') && text.ends_with("x\n"));
        assert!(text.lines().all(|line| line.len() == 1023));
    }

    #[test]
    fn lines_know_the_first_and_last_text() {
        let mut lines = Lines::default();
        lines.push("\n  first  \nmid");
        lines.push("dle\n\n");
        assert_eq!(lines.first(), Some("first"));
        assert_eq!(lines.last(), Some("middle"));
        lines.push("progress 10%\rprogress 100%");
        lines.finish();
        assert_eq!(lines.last(), Some("progress 100%"));
        assert_eq!(Lines::default().last(), None);
    }

    #[test]
    fn code_blocks_cannot_be_closed_from_inside() {
        assert_eq!(code_block("a\n"), "```text\na\n```");
        assert_eq!(code_block("x ```` y"), "`````text\nx ```` y\n`````");
    }

    #[test]
    fn long_lines_are_shortened() {
        assert_eq!(shorten("abcdef", 4), "abc…");
        assert_eq!(shorten("abc", 4), "abc");
    }
}
