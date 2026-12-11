//! Turning copies into stored clips and back: kinds, formats, identities and titles.

use std::fmt::Write as _;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use glinto_platform::clipboard::{Contents, Image};
use glinto_store::ClipKind;
use image::{ImageFormat, RgbaImage};

/// Format names of the stored copies.
pub const TEXT: &str = "text/plain";
pub const HTML: &str = "text/html";
pub const PNG: &str = "image/png";
/// A smaller copy of an image for the detail pane.
pub const THUMBNAIL: &str = "image/png;thumbnail";
pub const URI_LIST: &str = "text/uri-list";

/// Longest side of an image's thumbnail, in pixels.
pub const THUMBNAIL_SIZE: u32 = 640;
/// Characters of a title.
const TITLE_CHARS: usize = 120;

/// A copy ready for the store.
#[derive(Debug)]
pub struct Encoded {
    pub kind: ClipKind,
    pub formats: Vec<(&'static str, Vec<u8>)>,
    pub identity: Vec<u8>,
}

/// Encodes a copy for the store, or `None` when it holds nothing worth keeping (only
/// whitespace, or an image that cannot be encoded).
pub fn encode(contents: &Contents) -> Option<Encoded> {
    if !contents.files.is_empty() {
        let list = uri_list(&contents.files);
        let paths = contents
            .files
            .iter()
            .map(|path| path.to_string_lossy())
            .collect::<Vec<_>>()
            .join("\n");
        return Some(Encoded {
            kind: ClipKind::Files,
            identity: list.clone().into_bytes(),
            formats: vec![(URI_LIST, list.into_bytes()), (TEXT, paths.into_bytes())],
        });
    }
    if let Some(image) = &contents.image {
        let png = encode_png(image)?;
        let thumbnail = thumbnail(image).unwrap_or_else(|| png.clone());
        let mut identity = Vec::with_capacity(image.rgba.len() + 16);
        identity.extend_from_slice(&(image.width as u64).to_le_bytes());
        identity.extend_from_slice(&(image.height as u64).to_le_bytes());
        identity.extend_from_slice(&image.rgba);
        return Some(Encoded {
            kind: ClipKind::Image,
            formats: vec![(PNG, png), (THUMBNAIL, thumbnail)],
            identity,
        });
    }
    let text = contents
        .text
        .as_deref()
        .filter(|text| !text.trim().is_empty());
    let html = contents
        .html
        .as_deref()
        .filter(|html| !html.trim().is_empty());
    match (text, html) {
        (Some(text), html) => {
            let mut formats = vec![(TEXT, text.as_bytes().to_vec())];
            let kind = if let Some(html) = html {
                formats.push((HTML, html.as_bytes().to_vec()));
                ClipKind::Html
            } else if is_link(text) {
                ClipKind::Link
            } else if parse_color(text).is_some() {
                ClipKind::Color
            } else {
                ClipKind::Text
            };
            // The text identifies the copy, so pasting a rich copy as plain text later
            // counts as the same clip.
            Some(Encoded {
                kind,
                formats,
                identity: text.as_bytes().to_vec(),
            })
        }
        (None, Some(html)) => Some(Encoded {
            kind: ClipKind::Html,
            formats: vec![(HTML, html.as_bytes().to_vec())],
            identity: html.as_bytes().to_vec(),
        }),
        (None, None) => None,
    }
}

/// Rebuilds the contents to put back on the clipboard from a clip's formats.
pub fn decode(kind: ClipKind, mut format: impl FnMut(&str) -> Option<Vec<u8>>) -> Option<Contents> {
    let mut string =
        |name: &str| format(name).map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    let contents = match kind {
        ClipKind::Files => Contents {
            files: parse_uri_list(&string(URI_LIST)?),
            ..Contents::default()
        },
        ClipKind::Image => {
            let png = format(PNG)?;
            Contents {
                image: Some(decode_png(&png)?),
                ..Contents::default()
            }
        }
        ClipKind::Html => {
            let html = string(HTML);
            Contents {
                text: string(TEXT),
                html,
                ..Contents::default()
            }
        }
        ClipKind::Text | ClipKind::Link | ClipKind::Color => Contents::text(string(TEXT)?),
    };
    (!contents.is_empty()).then_some(contents)
}

/// A single absolute web or mail link, without spaces.
pub fn is_link(text: &str) -> bool {
    let text = text.trim();
    let lower = text.to_ascii_lowercase();
    !text.chars().any(char::is_whitespace)
        && ["http://", "https://", "mailto:"]
            .iter()
            .any(|scheme| lower.starts_with(scheme) && lower.len() > scheme.len())
}

/// A color written as `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`, as `rgb(r, g, b)` or
/// `rgba(r, g, b, a)`. Returns it as `#rrggbb` or `#rrggbbaa`.
pub fn parse_color(text: &str) -> Option<String> {
    let text = text.trim();
    if let Some(hex) = text.strip_prefix('#') {
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let expanded: String = match hex.len() {
            3 | 4 => hex.chars().flat_map(|c| [c, c]).collect(),
            6 | 8 => hex.to_owned(),
            _ => return None,
        };
        return Some(format!("#{}", expanded.to_ascii_lowercase()));
    }
    let lower = text.to_ascii_lowercase();
    let inner = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("rgb("))?
        .strip_suffix(')')?;
    let parts: Vec<&str> = inner
        .split(|c: char| c == ',' || c == '/' || c.is_whitespace())
        .filter(|part| !part.is_empty())
        .collect();
    if !(3..=4).contains(&parts.len()) {
        return None;
    }
    let mut hex = String::from("#");
    for part in &parts[..3] {
        let value: u8 = part.parse().ok()?;
        write!(hex, "{value:02x}").ok()?;
    }
    if let Some(alpha) = parts.get(3) {
        let alpha = match alpha.strip_suffix('%') {
            Some(percent) => percent.parse::<f64>().ok()? / 100.0,
            None => alpha.parse::<f64>().ok()?,
        };
        if !(0.0..=1.0).contains(&alpha) {
            return None;
        }
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "alpha is in 0..=1, so the product is in 0..=255"
        )]
        let byte = (alpha * 255.0).round() as u8;
        if byte != 255 {
            write!(hex, "{byte:02x}").ok()?;
        }
    }
    Some(hex)
}

/// A one-line title for a list row.
pub fn title(
    kind: ClipKind,
    text: Option<&str>,
    files: &[PathBuf],
    size: Option<(u32, u32)>,
) -> String {
    match kind {
        ClipKind::Image => match size {
            Some((width, height)) => format!("Image ({width}×{height})"),
            None => "Image".into(),
        },
        ClipKind::Files => match files {
            [] => "Files".into(),
            [one] => file_name(one),
            [first, rest @ ..] => format!("{} and {} more", file_name(first), rest.len()),
        },
        _ => text.map_or_else(|| "Rich Text".into(), first_line),
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| path.to_string_lossy(), |name| name.to_string_lossy())
        .into_owned()
}

/// The first line with text, whitespace collapsed, at most [`TITLE_CHARS`] characters.
pub fn first_line(text: &str) -> String {
    let line = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("");
    let mut title = String::new();
    for (count, word) in line.split_whitespace().enumerate() {
        if count > 0 {
            title.push(' ');
        }
        title.push_str(word);
    }
    if title.chars().count() > TITLE_CHARS {
        title = title.chars().take(TITLE_CHARS - 1).collect();
        title.push('…');
    }
    title
}

/// `file://` URIs, one per line, with CRLF line ends as RFC 2483 asks.
pub fn uri_list(files: &[PathBuf]) -> String {
    files
        .iter()
        .map(|path| file_uri(path))
        .collect::<Vec<_>>()
        .join("\r\n")
}

fn file_uri(path: &Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    let mut uri = String::from("file://");
    if !path.starts_with('/') {
        // A Windows drive path: file:///C:/...
        uri.push('/');
    }
    for byte in path.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' | b':' => {
                uri.push(char::from(byte));
            }
            _ => {
                let _ = write!(uri, "%{byte:02X}");
            }
        }
    }
    uri
}

/// Paths from a URI list; comments and anything but `file:` URIs are skipped.
pub fn parse_uri_list(list: &str) -> Vec<PathBuf> {
    list.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| line.strip_prefix("file://"))
        .filter_map(|rest| {
            // Skip an optional host ("localhost").
            let path = &rest[rest.find('/')?..];
            let decoded = percent_decode(path)?;
            let decoded = match decoded.as_bytes() {
                // file:///C:/x on Windows.
                [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => decoded[1..].to_owned(),
                _ => decoded,
            };
            Some(PathBuf::from(decoded))
        })
        .collect()
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            out.push(u8::from_str_radix(input.get(i + 1..i + 3)?, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn rgba_image(image: &Image) -> Option<RgbaImage> {
    RgbaImage::from_raw(
        u32::try_from(image.width).ok()?,
        u32::try_from(image.height).ok()?,
        image.rgba.clone(),
    )
}

/// PNG bytes of an image.
pub fn encode_png(image: &Image) -> Option<Vec<u8>> {
    write_png(&rgba_image(image)?)
}

fn write_png(image: &RgbaImage) -> Option<Vec<u8>> {
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

/// A copy no larger than [`THUMBNAIL_SIZE`] on its longer side, or `None` when the image
/// is that small already.
fn thumbnail(image: &Image) -> Option<Vec<u8>> {
    let rgba = rgba_image(image)?;
    let (width, height) = rgba.dimensions();
    let longest = width.max(height);
    if longest <= THUMBNAIL_SIZE {
        return None;
    }
    let scale = f64::from(THUMBNAIL_SIZE) / f64::from(longest);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "scaled down from u32 dimensions, so in range"
    )]
    let (w, h) = (
        ((f64::from(width) * scale).round() as u32).max(1),
        ((f64::from(height) * scale).round() as u32).max(1),
    );
    write_png(&image::imageops::thumbnail(&rgba, w, h))
}

/// Decodes PNG bytes to an image.
pub fn decode_png(png: &[u8]) -> Option<Image> {
    let decoded = image::load_from_memory_with_format(png, ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (width, height) = decoded.dimensions();
    Some(Image {
        width: width as usize,
        height: height as usize,
        rgba: decoded.into_raw(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Width and height of PNG bytes, read from the header.
    fn png_size(png: &[u8]) -> Option<(u32, u32)> {
        // Signature (8), IHDR length (4) and type (4), then width and height.
        let header = png.get(16..24)?;
        let width = u32::from_be_bytes(header[..4].try_into().ok()?);
        let height = u32::from_be_bytes(header[4..].try_into().ok()?);
        (png.starts_with(b"\x89PNG\r\n\x1a\n")).then_some((width, height))
    }

    fn image(width: usize, height: usize) -> Image {
        Image {
            width,
            height,
            rgba: (0..width * height * 4)
                .map(|i| u8::try_from(i % 251).expect("below 251"))
                .collect(),
        }
    }

    #[test]
    fn kinds_are_detected() {
        let kind = |contents: Contents| encode(&contents).map(|e| e.kind);
        assert_eq!(kind(Contents::text("hello world")), Some(ClipKind::Text));
        assert_eq!(
            kind(Contents::text(" https://example.com/a?b=c ")),
            Some(ClipKind::Link)
        );
        assert_eq!(
            kind(Contents::text("https://example.com and more")),
            Some(ClipKind::Text)
        );
        assert_eq!(kind(Contents::text("#FF8800")), Some(ClipKind::Color));
        assert_eq!(kind(Contents::text("   \n\t")), None);
        assert_eq!(kind(Contents::default()), None);
        let rich = Contents {
            text: Some("bold".into()),
            html: Some("<b>bold</b>".into()),
            ..Contents::default()
        };
        assert_eq!(kind(rich), Some(ClipKind::Html));
        let files = Contents {
            files: vec!["/tmp/a b.txt".into()],
            text: Some("/tmp/a b.txt".into()),
            ..Contents::default()
        };
        assert_eq!(kind(files), Some(ClipKind::Files));
        let picture = Contents {
            image: Some(image(2, 2)),
            ..Contents::default()
        };
        assert_eq!(kind(picture), Some(ClipKind::Image));
    }

    #[test]
    fn colors_are_normalised() {
        assert_eq!(parse_color("#F80").as_deref(), Some("#ff8800"));
        assert_eq!(parse_color("#f808").as_deref(), Some("#ff880088"));
        assert_eq!(parse_color("#ff880080").as_deref(), Some("#ff880080"));
        assert_eq!(parse_color("rgb(255, 136, 0)").as_deref(), Some("#ff8800"));
        assert_eq!(
            parse_color("rgba(255 136 0 / 50%)").as_deref(),
            Some("#ff880080")
        );
        assert_eq!(parse_color("rgba(255,136,0,1)").as_deref(), Some("#ff8800"));
        for bad in [
            "#ff888",
            "#gg8800",
            "rgb(256,0,0)",
            "rgb(1,2)",
            "ff8800",
            "#",
        ] {
            assert_eq!(parse_color(bad), None, "{bad}");
        }
    }

    #[test]
    fn every_kind_round_trips() {
        let cases = [
            Contents::text("plain"),
            Contents::text("https://example.com"),
            Contents {
                text: Some("bold".into()),
                html: Some("<b>bold</b>".into()),
                ..Contents::default()
            },
            Contents {
                files: vec!["/tmp/a b/ü.txt".into(), "/home/x/#1%.md".into()],
                ..Contents::default()
            },
            Contents {
                image: Some(image(3, 2)),
                ..Contents::default()
            },
        ];
        for contents in cases {
            let encoded = encode(&contents).expect("encoded");
            let formats = encoded.formats;
            let decoded = decode(encoded.kind, |name| {
                formats
                    .iter()
                    .find(|(format, _)| *format == name)
                    .map(|(_, bytes)| bytes.clone())
            })
            .expect("decoded");
            assert_eq!(decoded.text, contents.text.clone().or(decoded.text.clone()));
            assert_eq!(decoded.html, contents.html);
            assert_eq!(decoded.image, contents.image);
            assert_eq!(decoded.files, contents.files);
        }
    }

    #[test]
    fn rich_and_plain_copies_of_the_same_text_share_an_identity() {
        let plain = encode(&Contents::text("same")).expect("plain");
        let rich = encode(&Contents {
            text: Some("same".into()),
            html: Some("<i>same</i>".into()),
            ..Contents::default()
        })
        .expect("rich");
        assert_eq!(plain.identity, rich.identity);
    }

    #[test]
    fn large_images_get_a_thumbnail() {
        let encoded = encode(&Contents {
            image: Some(image(1280, 320)),
            ..Contents::default()
        })
        .expect("encoded");
        let format = |name| {
            encoded
                .formats
                .iter()
                .find(|(format, _)| *format == name)
                .map(|(_, bytes)| bytes.as_slice())
        };
        assert_eq!(format(PNG).and_then(png_size), Some((1280, 320)));
        assert_eq!(format(THUMBNAIL).and_then(png_size), Some((640, 160)));
    }

    #[test]
    fn titles() {
        assert_eq!(
            title(
                ClipKind::Text,
                Some("\n\n  first   line \nsecond"),
                &[],
                None
            ),
            "first line"
        );
        assert_eq!(
            title(ClipKind::Image, None, &[], Some((800, 600))),
            "Image (800×600)"
        );
        let files = [PathBuf::from("/a/report.pdf"), PathBuf::from("/a/b.txt")];
        assert_eq!(
            title(ClipKind::Files, None, &files[..1], None),
            "report.pdf"
        );
        assert_eq!(
            title(ClipKind::Files, None, &files, None),
            "report.pdf and 1 more"
        );
        let long = "x".repeat(500);
        assert_eq!(first_line(&long).chars().count(), TITLE_CHARS);
    }

    #[test]
    fn uri_lists_escape_and_parse_paths() {
        let files = [
            PathBuf::from("/tmp/a b/ü#.txt"),
            PathBuf::from("C:\\Users\\me\\x y.txt"),
        ];
        let list = uri_list(&files);
        assert_eq!(
            list,
            "file:///tmp/a%20b/%C3%BC%23.txt\r\nfile:///C:/Users/me/x%20y.txt"
        );
        let parsed = parse_uri_list(&format!(
            "# comment\r\n{list}\r\nhttps://x\r\nfile://localhost/etc/hosts"
        ));
        assert_eq!(
            parsed,
            [
                PathBuf::from("/tmp/a b/ü#.txt"),
                PathBuf::from("C:/Users/me/x y.txt"),
                PathBuf::from("/etc/hosts"),
            ]
        );
    }
}
