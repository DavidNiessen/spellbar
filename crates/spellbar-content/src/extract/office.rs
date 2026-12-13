//! The text of Office Open XML (`.docx`, `.xlsx`, `.pptx`) and `OpenDocument` (`.odt`, `.ods`,
//! `.odp`) files: ZIP archives of XML parts. Only the parts with the document's text are read,
//! each at most [`MAX_PART_BYTES`] unpacked, so a crafted archive cannot exhaust memory.

use std::fs::File;
use std::io::Read as _;
use std::path::Path;

use quick_xml::events::Event;
use quick_xml::reader::Reader;

use super::ExtractError;

/// Most bytes unpacked from one part.
const MAX_PART_BYTES: u64 = 64 * 1024 * 1024;
/// Most parts read from one archive (slides, sheets).
const MAX_PARTS: usize = 2_000;

/// How the text of one kind of XML part is laid out.
struct Layout {
    /// Elements whose text is the document's, by local name; empty for every element.
    text: &'static [&'static str],
    /// Elements after which a line ends.
    lines: &'static [&'static str],
    /// Elements that stand for a tab.
    tabs: &'static [&'static str],
    /// Elements that stand for a line break.
    breaks: &'static [&'static str],
    /// Elements that stand for a space (`OpenDocument`'s `text:s`).
    spaces: &'static [&'static str],
}

const WORD: Layout = Layout {
    text: &["t"],
    lines: &["p", "tr"],
    tabs: &["tab"],
    breaks: &["br", "cr"],
    spaces: &[],
};

const SLIDES: Layout = Layout {
    text: &["t"],
    lines: &["p"],
    tabs: &["tab"],
    breaks: &["br"],
    spaces: &[],
};

const SHARED_STRINGS: Layout = Layout {
    text: &["t"],
    lines: &["si"],
    tabs: &[],
    breaks: &[],
    spaces: &[],
};

const OPEN_DOCUMENT: Layout = Layout {
    text: &[],
    lines: &["p", "h", "table-row", "list-item"],
    tabs: &["tab", "table-cell"],
    breaks: &["line-break"],
    spaces: &["s"],
};

pub(super) fn to_text(path: &Path) -> Result<String, ExtractError> {
    let file = File::open(path).map_err(|error| ExtractError::Io(error.to_string()))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|error| ExtractError::Unreadable(format!("not an Office file: {error}")))?;
    let names: Vec<String> = archive
        .file_names()
        .filter_map(Result::ok)
        .map(std::borrow::Cow::into_owned)
        .collect();
    let ext = path
        .extension()
        .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let mut out = String::new();
    let mut read = |archive: &mut zip::ZipArchive<File>, name: &str, layout: &Layout| {
        if let Some(xml) = part(archive, name)? {
            xml_text(&xml, layout, &mut out);
            out.push('\n');
        }
        Ok::<(), ExtractError>(())
    };
    match ext.chars().next() {
        Some('d') => {
            read(&mut archive, "word/document.xml", &WORD)?;
            for name in numbered(&names, "word/header", ".xml")
                .into_iter()
                .chain(numbered(&names, "word/footer", ".xml"))
                .chain([
                    "word/footnotes.xml".to_owned(),
                    "word/endnotes.xml".to_owned(),
                ])
            {
                read(&mut archive, &name, &WORD)?;
            }
        }
        Some('x') => {
            read(&mut archive, "xl/sharedStrings.xml", &SHARED_STRINGS)?;
            for name in numbered(&names, "xl/worksheets/sheet", ".xml") {
                if let Some(xml) = part(&mut archive, &name)? {
                    sheet_text(&xml, &mut out);
                }
            }
        }
        Some('p') => {
            for name in numbered(&names, "ppt/slides/slide", ".xml")
                .into_iter()
                .chain(numbered(&names, "ppt/notesSlides/notesSlide", ".xml"))
            {
                read(&mut archive, &name, &SLIDES)?;
            }
        }
        Some('o') => read(&mut archive, "content.xml", &OPEN_DOCUMENT)?,
        _ => return Err(ExtractError::Unreadable("not an Office file".into())),
    }
    Ok(out)
}

/// The parts named `<prefix><number><suffix>`, in the order of their numbers.
fn numbered(names: &[String], prefix: &str, suffix: &str) -> Vec<String> {
    let mut found: Vec<(u32, &String)> = names
        .iter()
        .filter_map(|name| {
            let number = name.strip_prefix(prefix)?.strip_suffix(suffix)?;
            Some((number.parse().ok()?, name))
        })
        .collect();
    found.sort_unstable();
    found
        .into_iter()
        .take(MAX_PARTS)
        .map(|(_, name)| name.clone())
        .collect()
}

/// A part's unpacked bytes, at most [`MAX_PART_BYTES`]; `None` when the archive has no such
/// part.
fn part(archive: &mut zip::ZipArchive<File>, name: &str) -> Result<Option<Vec<u8>>, ExtractError> {
    let entry = match archive.by_name(name) {
        Ok(entry) => entry,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(error) => return Err(ExtractError::Unreadable(error.to_string())),
    };
    let mut bytes = Vec::new();
    entry
        .take(MAX_PART_BYTES)
        .read_to_end(&mut bytes)
        .map_err(|error| ExtractError::Unreadable(error.to_string()))?;
    Ok(Some(bytes))
}

fn local(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, local)| local)
}

/// Appends the text of `xml` laid out as `layout` says.
fn xml_text(xml: &[u8], layout: &Layout, out: &mut String) {
    let mut reader = Reader::from_reader(xml);
    let mut buffer = Vec::new();
    // Depth inside elements whose text counts.
    let mut inside = 0_usize;
    loop {
        match reader.read_event_into(&mut buffer) {
            Ok(Event::Start(start)) => {
                let name = local(start.name().as_ref()).to_owned();
                if layout.text.contains(&name.as_str()) {
                    inside += 1;
                }
                if layout.tabs.contains(&name.as_str()) && !out.ends_with(['\n', '\t']) {
                    out.push('\t');
                }
            }
            Ok(Event::Empty(empty)) => {
                let qname = empty.name();
                let name = local(qname.as_ref());
                if layout.tabs.contains(&name) {
                    out.push('\t');
                } else if layout.breaks.contains(&name) || layout.lines.contains(&name) {
                    out.push('\n');
                } else if layout.spaces.contains(&name) {
                    out.push(' ');
                }
            }
            Ok(Event::End(end)) => {
                let qname = end.name();
                let name = local(qname.as_ref());
                if layout.text.contains(&name) {
                    inside = inside.saturating_sub(1);
                }
                if layout.lines.contains(&name) && !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            Ok(Event::Text(text)) => {
                if layout.text.is_empty() || inside > 0 {
                    out.push_str(&text.xml10_content());
                }
            }
            Ok(Event::GeneralRef(reference)) => {
                if layout.text.is_empty() || inside > 0 {
                    push_reference(&reference, out);
                }
            }
            Ok(Event::CData(data)) => {
                if layout.text.is_empty() || inside > 0 {
                    out.push_str(&data.xml10_content());
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            Ok(_) => {}
        }
        buffer.clear();
    }
}

/// An entity or character reference, such as `&amp;` or `&#8364;`.
fn push_reference(reference: &quick_xml::events::BytesRef<'_>, out: &mut String) {
    if let Ok(Some(c)) = reference.resolve_char_ref() {
        out.push(c);
        return;
    }
    let name = reference.as_ref();
    out.push_str(match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        _ => return,
    });
}

/// The text of a worksheet: inline strings and the values of cells that are not shared
/// strings (those are read from the shared strings), one row per line.
fn sheet_text(xml: &[u8], out: &mut String) {
    let mut reader = Reader::from_reader(xml);
    let mut buffer = Vec::new();
    let mut shared_cell = false;
    let mut in_value = false;
    loop {
        match reader.read_event_into(&mut buffer) {
            Ok(Event::Start(start)) => match local(start.name().as_ref()).to_owned().as_str() {
                "c" => {
                    shared_cell = start
                        .try_get_attribute("t")
                        .ok()
                        .flatten()
                        .is_some_and(|kind| &*kind.value == "s");
                }
                "v" => in_value = !shared_cell,
                "t" => in_value = true,
                _ => {}
            },
            Ok(Event::End(end)) => match local(end.name().as_ref()).to_owned().as_str() {
                "v" | "t" => {
                    if in_value {
                        out.push('\t');
                    }
                    in_value = false;
                }
                "row" => {
                    if out.ends_with('\t') {
                        out.pop();
                    }
                    out.push('\n');
                }
                _ => {}
            },
            Ok(Event::Text(text)) if in_value => out.push_str(&text.xml10_content()),
            Ok(Event::GeneralRef(reference)) if in_value => push_reference(&reference, out),
            Ok(Event::Eof) | Err(_) => break,
            Ok(_) => {}
        }
        buffer.clear();
    }
}
