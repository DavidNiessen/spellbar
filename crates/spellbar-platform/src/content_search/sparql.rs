//! The SPARQL query LocalSearch (formerly Tracker) answers for a [`ContentQuery`], and the
//! cursor its endpoint writes the results in.
//!
//! The miner keeps each file as a data object (`nie:url`, `nfo:fileLastModified`) and what was
//! extracted from it as an information element stored as that object (`nie:isStoredAs`), whose
//! text properties are in the full-text index. `fts:match` searches that index: TinySPARQL
//! breaks the text into words with its own tokenizer, ignoring operators and wildcards, and
//! makes the last word a prefix, so words are sent as typed with the phrases first, and the
//! word being typed (the last) still matches. Every value the user typed is a query argument
//! (`~name`), never part of the query text.
//!
//! The endpoint's `Query` method writes the rows to a file descriptor: for each row the number
//! of columns, the type of each value, the end offset of each value in the strings that
//! follow, then the values, each ended by a NUL, all numbers as native-endian 32-bit integers
//! ([`parse_cursor`]).

use std::path::{Path, PathBuf};

use super::{ContentQuery, Snippet};

/// What marks the start of a match in a snippet: a private-use character no document uses.
pub(crate) const MATCH_START: &str = "\u{E000}";
/// What marks the end of a match in a snippet.
pub(crate) const MATCH_END: &str = "\u{E001}";
/// Words of context in a snippet.
const SNIPPET_WORDS: u32 = 14;

/// A SPARQL query with its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sparql {
    /// The query text, with `~name` where an argument goes.
    pub text: String,
    /// The arguments, by name without the `~`, all strings.
    pub arguments: Vec<(String, String)>,
}

/// The text for `fts:match`: phrases in quotes, then the words; `None` when there is nothing
/// to look for.
pub(crate) fn fts_text(query: &ContentQuery) -> Option<String> {
    let (phrases, words): (Vec<_>, Vec<_>) = query.terms().partition(|term| term.phrase);
    let parts: Vec<String> = phrases
        .into_iter()
        .map(|term| format!("\"{}\"", term.text))
        .chain(words.into_iter().map(|term| term.text))
        .collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// The query for `query` below `folders` (none: anywhere), or `None` when there is nothing to
/// look for.
pub(crate) fn query(query: &ContentQuery, folders: &[PathBuf]) -> Option<Sparql> {
    let fts = fts_text(query)?;
    let mut arguments = vec![("match".to_owned(), fts)];
    let mut filters = Vec::new();
    let prefixes: Vec<String> = folders
        .iter()
        .enumerate()
        .map(|(i, folder)| {
            arguments.push((format!("folder{i}"), folder_url(folder)));
            format!("STRSTARTS(?url, ~folder{i})")
        })
        .collect();
    if !prefixes.is_empty() {
        filters.push(format!("FILTER ({})", prefixes.join(" || ")));
    }
    let extensions: Vec<String> = query
        .clean_extensions()
        .into_iter()
        .enumerate()
        .map(|(i, ext)| {
            arguments.push((format!("ext{i}"), format!(".{}", encode_path(&ext))));
            format!("STRENDS(LCASE(?url), ~ext{i})")
        })
        .collect();
    if !extensions.is_empty() {
        filters.push(format!("FILTER ({})", extensions.join(" || ")));
    }
    let text = format!(
        "SELECT ?url ?modified (fts:snippet(?ie, \"{start}\", \"{end}\", \"…\", {SNIPPET_WORDS}) AS ?snippet) \
         WHERE {{ \
         ?ie fts:match ~match ; nie:isStoredAs ?file . \
         ?file nie:url ?url . \
         OPTIONAL {{ ?file nfo:fileLastModified ?modified }} \
         FILTER NOT EXISTS {{ ?ie a nfo:Folder }} \
         {filters} \
         }} ORDER BY DESC(fts:rank(?ie)) LIMIT {limit}",
        start = escape_unicode(MATCH_START),
        end = escape_unicode(MATCH_END),
        filters = filters.join(" "),
        limit = query.clamped_limit(),
    );
    Some(Sparql { text, arguments })
}

/// `\uXXXX` escapes for a string literal.
fn escape_unicode(text: &str) -> String {
    use std::fmt::Write as _;
    text.chars().fold(String::new(), |mut out, c| {
        let _ = write!(out, "\\u{:04X}", u32::from(c));
        out
    })
}

/// The `file://` URL of a folder, ending with a slash so that `/home/a` does not match
/// `/home/ab`.
pub(crate) fn folder_url(folder: &Path) -> String {
    let mut url = file_url(folder);
    if !url.ends_with('/') {
        url.push('/');
    }
    url
}

/// The `file://` URL of a path, percent-encoded as the miner writes it.
pub(crate) fn file_url(path: &Path) -> String {
    format!("file://{}", encode_path(&path.to_string_lossy()))
}

/// Percent-encodes what a URL path cannot hold as it is.
fn encode_path(path: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~!$&'()*+,;=:@".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// The path of a local `file://` URL.
pub(crate) fn path_from_url(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    // A host other than the local one cannot be opened.
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path.starts_with('/') {
        return None;
    }
    let bytes = path.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(hex) = bytes.get(i + 1..i + 3)
            && let Ok(hex) = std::str::from_utf8(hex)
            && let Ok(byte) = u8::from_str_radix(hex, 16)
        {
            decoded.push(byte);
            i += 3;
        } else {
            decoded.push(bytes[i]);
            i += 1;
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt as _;
        Some(PathBuf::from(std::ffi::OsString::from_vec(decoded)))
    }
    #[cfg(not(unix))]
    {
        Some(PathBuf::from(
            String::from_utf8_lossy(&decoded).into_owned(),
        ))
    }
}

/// A snippet as `fts:snippet` wrote it, with the markers of [`query`].
pub(crate) fn snippet(marked: &str) -> Option<Snippet> {
    let snippet = Snippet::from_marked(marked, MATCH_START, MATCH_END);
    (!snippet.text.is_empty()).then_some(snippet)
}

/// The rows of a cursor as the endpoint writes it: each row's values, `None` for unbound
/// ones.
pub(crate) fn parse_cursor(mut bytes: &[u8]) -> Result<Vec<Vec<Option<String>>>, String> {
    /// `TRACKER_SPARQL_VALUE_TYPE_UNBOUND`.
    const UNBOUND: i32 = 0;
    let mut rows = Vec::new();
    while !bytes.is_empty() {
        let columns = read_count(&mut bytes)?;
        let types = (0..columns)
            .map(|_| read_i32(&mut bytes))
            .collect::<Result<Vec<_>, _>>()?;
        let offsets = (0..columns)
            .map(|_| read_count(&mut bytes))
            .collect::<Result<Vec<_>, _>>()?;
        // Each offset is where its value's NUL is; the last one ends the row.
        let len = offsets.last().map_or(0, |last| last + 1);
        let data = bytes
            .get(..len)
            .ok_or_else(|| format!("a row needs {len} bytes, {} left", bytes.len()))?;
        bytes = &bytes[len..];
        let mut start = 0;
        let mut row = Vec::with_capacity(columns);
        for (value_type, end) in types.into_iter().zip(offsets) {
            let value = data
                .get(start..end)
                .filter(|_| end >= start)
                .ok_or_else(|| format!("value at {start}..{end} out of the row"))?;
            start = end + 1;
            row.push((value_type != UNBOUND).then(|| String::from_utf8_lossy(value).into_owned()));
        }
        rows.push(row);
    }
    Ok(rows)
}

fn read_i32(bytes: &mut &[u8]) -> Result<i32, String> {
    let (head, rest) = bytes
        .split_first_chunk::<4>()
        .ok_or_else(|| "the cursor ends in a number".to_owned())?;
    *bytes = rest;
    Ok(i32::from_ne_bytes(*head))
}

/// A number that counts or locates something: not negative.
fn read_count(bytes: &mut &[u8]) -> Result<usize, String> {
    let value = read_i32(bytes)?;
    usize::try_from(value).map_err(|_| format!("{value} is no count"))
}
