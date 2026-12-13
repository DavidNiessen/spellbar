//! The text of an RTF document: control words and destinations that are not text (fonts,
//! colours, pictures, `{\*…}` groups) left out, escapes and paragraph marks turned into
//! characters.

/// Destinations whose contents are not the document's text.
const SKIPPED: &[&str] = &[
    "fonttbl",
    "colortbl",
    "stylesheet",
    "info",
    "pict",
    "header",
    "footer",
    "headerl",
    "headerr",
    "footerl",
    "footerr",
    "listtable",
    "listoverridetable",
    "rsidtbl",
    "generator",
    "xmlnstbl",
    "themedata",
    "colorschememapping",
    "latentstyles",
    "datastore",
    "object",
    "fldinst",
];

#[expect(
    clippy::too_many_lines,
    reason = "one state machine over the bytes reads best in one piece"
)]
pub(super) fn to_text(bytes: &[u8]) -> String {
    let mut out = String::new();
    // Per group: whether its text is skipped.
    let mut skip_stack: Vec<bool> = vec![false];
    // Characters to drop after a \uN, as \ucN says.
    let mut uc = 1_usize;
    let mut pending_skip = 0_usize;
    let mut i = 0;
    let skipping = |stack: &Vec<bool>| stack.last().copied().unwrap_or(false);
    while i < bytes.len() {
        let byte = bytes[i];
        match byte {
            b'{' => {
                let inherited = skipping(&skip_stack);
                let starred = bytes.get(i + 1..i + 3) == Some(b"\\*");
                skip_stack.push(inherited || starred);
                i += 1;
            }
            b'}' => {
                if skip_stack.len() > 1 {
                    skip_stack.pop();
                }
                i += 1;
            }
            b'\\' => {
                i += 1;
                let Some(&next) = bytes.get(i) else { break };
                if next == b'\'' {
                    // \'hh: a character in the document's code page, taken as Windows-1252.
                    let hex = bytes.get(i + 1..i + 3).and_then(|hex| {
                        u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()
                    });
                    i += 3;
                    if let Some(code) = hex {
                        if pending_skip > 0 {
                            pending_skip -= 1;
                        } else if !skipping(&skip_stack) {
                            out.push_str(&super::text::windows_1252(&[code]));
                        }
                    }
                    continue;
                }
                if !next.is_ascii_alphabetic() {
                    // Control symbols: \\ \{ \} are characters, \~ a space, others ignored.
                    if !skipping(&skip_stack) {
                        match next {
                            b'\\' | b'{' | b'}' => out.push(char::from(next)),
                            b'~' => out.push(' '),
                            b'\n' | b'\r' => out.push('\n'),
                            _ => {}
                        }
                    }
                    i += 1;
                    continue;
                }
                let start = i;
                while bytes.get(i).is_some_and(u8::is_ascii_alphabetic) {
                    i += 1;
                }
                let word = std::str::from_utf8(&bytes[start..i]).unwrap_or_default();
                let num_start = i;
                if bytes.get(i) == Some(&b'-') {
                    i += 1;
                }
                while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                    i += 1;
                }
                let number: Option<i32> = std::str::from_utf8(&bytes[num_start..i])
                    .ok()
                    .and_then(|text| text.parse().ok());
                if bytes.get(i) == Some(&b' ') {
                    i += 1;
                }
                if SKIPPED.contains(&word) {
                    if let Some(top) = skip_stack.last_mut() {
                        *top = true;
                    }
                    continue;
                }
                if skipping(&skip_stack) {
                    continue;
                }
                match word {
                    "par" | "line" | "sect" | "page" | "row" => out.push('\n'),
                    "tab" | "cell" => out.push('\t'),
                    "emdash" => out.push('—'),
                    "endash" => out.push('–'),
                    "lquote" => out.push('‘'),
                    "rquote" => out.push('’'),
                    "ldblquote" => out.push('“'),
                    "rdblquote" => out.push('”'),
                    "bullet" => out.push('•'),
                    "uc" => uc = number.and_then(|n| usize::try_from(n).ok()).unwrap_or(1),
                    "u" => {
                        if let Some(code) = number {
                            // Negative values are code units above 32767.
                            let unit = if code < 0 { code + 65536 } else { code };
                            if let Some(c) = u32::try_from(unit).ok().and_then(char::from_u32) {
                                out.push(c);
                            }
                            pending_skip = uc;
                        }
                    }
                    _ => {}
                }
            }
            b'\r' | b'\n' => i += 1,
            _ => {
                if pending_skip > 0 {
                    pending_skip -= 1;
                } else if !skipping(&skip_stack) {
                    out.push(char::from(byte));
                }
                i += 1;
            }
        }
    }
    out
}
