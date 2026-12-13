//! Tests of the extractors, with documents built here.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use super::*;

/// A recognizer that "reads" the file's name, or is missing.
pub(crate) struct FakeRecognizer {
    pub available: bool,
}

impl Recognizer for FakeRecognizer {
    fn available(&self) -> bool {
        self.available
    }

    fn recognize(&self, path: &Path) -> Result<String, String> {
        std::fs::read_to_string(path.with_extension("ocr"))
            .map_err(|error| format!("no text: {error}"))
    }
}

/// Writes a ZIP archive of `parts` at `path`.
pub(crate) fn zip(path: &Path, parts: &[(&str, &str)]) {
    let file = std::fs::File::create(path).expect("create");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, text) in parts {
        writer.start_file(*name, options).expect("start");
        writer.write_all(text.as_bytes()).expect("write");
    }
    writer.finish().expect("finish");
}

/// A one-page PDF with `text` in Helvetica.
pub(crate) fn pdf(text: &str) -> Vec<u8> {
    let content = format!("BT /F1 24 Tf 72 700 Td ({text}) Tj ET");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
         /Resources << /Font << /F1 5 0 R >> >> >>"
            .to_owned(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_owned(),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (number, object) in (1..).zip(&objects) {
        offsets.push(out.len());
        out.extend_from_slice(format!("{number} 0 obj\n{object}\nendobj\n").as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).expect("write");
    path
}

fn words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

const NONE: FakeRecognizer = FakeRecognizer { available: false };

#[test]
fn reads_text_in_its_encoding() {
    let dir = tempfile::tempdir().expect("tempdir");
    let utf8 = write(dir.path(), "a.md", "# Café\n\nmarmalade".as_bytes());
    assert_eq!(
        extract(&utf8, ContentKind::Text, &NONE).expect("extract"),
        "# Café\n\nmarmalade"
    );

    let mut utf16 = vec![0xFF, 0xFE];
    for unit in "Grüße".encode_utf16() {
        utf16.extend_from_slice(&unit.to_le_bytes());
    }
    let utf16 = write(dir.path(), "b.txt", &utf16);
    assert_eq!(
        extract(&utf16, ContentKind::Text, &NONE).expect("extract"),
        "Grüße"
    );

    let latin = write(dir.path(), "c.txt", b"na\xefve \x93quote\x94");
    assert_eq!(
        extract(&latin, ContentKind::Text, &NONE).expect("extract"),
        "naïve “quote”"
    );

    let binary = write(dir.path(), "d.txt", b"\x00\x01\x02ELF");
    assert!(matches!(
        extract(&binary, ContentKind::Code, &NONE),
        Err(ExtractError::Unreadable(_))
    ));
    assert!(matches!(
        extract(&dir.path().join("missing.txt"), ContentKind::Text, &NONE),
        Err(ExtractError::Io(_))
    ));
}

#[test]
fn cuts_long_text_at_a_character() {
    let long = "é".repeat(MAX_TEXT_BYTES);
    let cut = truncate(long);
    assert!(cut.len() <= MAX_TEXT_BYTES);
    assert!(cut.chars().all(|c| c == 'é'));
}

#[test]
fn reads_rtf() {
    let dir = tempfile::tempdir().expect("tempdir");
    let rtf = write(
        dir.path(),
        "letter.rtf",
        format!("{{{B}rtf1{B}ansi{{{B}fonttbl{{{B}f0 Helvetica;}}}}{{{B}colortbl;{B}red0{B}green0{B}blue0;}}{{{B}*{B}generator Writer}}{B}f0 Dear caf{B}'e9 owner,{B}par The {{{B}b marmalade}} costs {B}u8364? 3.{B}par}}", B = '\\').as_bytes(),
    );
    assert_eq!(
        extract(&rtf, ContentKind::Text, &NONE).expect("extract"),
        "Dear café owner,\nThe marmalade costs € 3.\n"
    );
}

#[test]
fn reads_pdf() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = write(dir.path(), "report.pdf", &pdf("Quarterly marmalade report"));
    let text = extract(&path, ContentKind::Pdf, &NONE).expect("extract");
    assert_eq!(words(&text), "Quarterly marmalade report");
    let broken = write(dir.path(), "broken.pdf", b"%PDF-1.4 nothing else");
    assert!(matches!(
        extract(&broken, ContentKind::Pdf, &NONE),
        Err(ExtractError::Unreadable(_))
    ));
}

#[test]
fn reads_office_documents() {
    let dir = tempfile::tempdir().expect("tempdir");
    let docx = dir.path().join("letter.docx");
    zip(
        &docx,
        &[
            (
                "word/document.xml",
                r#"<w:document xmlns:w="w"><w:body><w:p><w:r><w:t>Dear</w:t></w:r><w:r><w:t xml:space="preserve"> Ada &amp; Bob</w:t></w:r></w:p><w:p><w:r><w:t>Second</w:t><w:tab/><w:t>line</w:t></w:r></w:p></w:body></w:document>"#,
            ),
            (
                "word/header1.xml",
                r#"<w:hdr xmlns:w="w"><w:p><w:r><w:t>Confidential</w:t></w:r></w:p></w:hdr>"#,
            ),
        ],
    );
    assert_eq!(
        extract(&docx, ContentKind::Office, &NONE)
            .expect("extract")
            .trim(),
        "Dear Ada & Bob\nSecond\tline\n\nConfidential"
    );

    let xlsx = dir.path().join("budget.xlsx");
    zip(
        &xlsx,
        &[
            (
                "xl/sharedStrings.xml",
                r"<sst><si><t>Item</t></si><si><t>Marmalade</t></si></sst>",
            ),
            (
                "xl/worksheets/sheet1.xml",
                r#"<worksheet><sheetData><row><c t="s"><v>0</v></c><c><v>42.5</v></c><c t="inlineStr"><is><t>inline note</t></is></c></row></sheetData></worksheet>"#,
            ),
        ],
    );
    let text = extract(&xlsx, ContentKind::Office, &NONE).expect("extract");
    assert_eq!(words(&text), "Item Marmalade 42.5 inline note");
    assert!(
        !text.contains("\t0"),
        "shared string indexes are not text: {text:?}"
    );

    let pptx = dir.path().join("deck.pptx");
    zip(
        &pptx,
        &[
            (
                "ppt/slides/slide10.xml",
                r#"<p:sld xmlns:a="a" xmlns:p="p"><a:p><a:r><a:t>Tenth</a:t></a:r></a:p></p:sld>"#,
            ),
            (
                "ppt/slides/slide2.xml",
                r#"<p:sld xmlns:a="a" xmlns:p="p"><a:p><a:r><a:t>Second</a:t></a:r></a:p></p:sld>"#,
            ),
        ],
    );
    assert_eq!(
        words(&extract(&pptx, ContentKind::Office, &NONE).expect("extract")),
        "Second Tenth"
    );

    let odt = dir.path().join("essay.odt");
    zip(
        &odt,
        &[(
            "content.xml",
            r#"<office:document-content xmlns:office="o" xmlns:text="t"><office:body><office:text><text:h>Title</text:h><text:p>One<text:s/>two<text:line-break/>three</text:p></office:text></office:body></office:document-content>"#,
        )],
    );
    assert_eq!(
        extract(&odt, ContentKind::Office, &NONE)
            .expect("extract")
            .trim(),
        "Title\nOne two\nthree"
    );

    let fake = write(dir.path(), "fake.docx", b"not a zip");
    assert!(matches!(
        extract(&fake, ContentKind::Office, &NONE),
        Err(ExtractError::Unreadable(_))
    ));
}

#[test]
fn recognises_images_when_it_can() {
    let dir = tempfile::tempdir().expect("tempdir");
    let image = write(dir.path(), "shot.png", b"png");
    write(dir.path(), "shot.ocr", b"Invoice 42");
    assert_eq!(
        extract(&image, ContentKind::Image, &NONE),
        Err(ExtractError::NoRecognizer)
    );
    let ocr = FakeRecognizer { available: true };
    assert_eq!(
        extract(&image, ContentKind::Image, &ocr).expect("extract"),
        "Invoice 42"
    );
}
