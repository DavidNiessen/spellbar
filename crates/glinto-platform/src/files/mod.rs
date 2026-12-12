//! Files and folders: their types, their icons, and the ones the user worked with recently
//! ([`recent`], FILE-8).

use std::path::Path;

use crate::Result;
use crate::apps::IconRef;

mod kind;
pub mod recent;

pub use kind::FileKind;

/// The MIME type of folders, as the freedesktop shared MIME database names it.
pub const FOLDER_MIME_TYPE: &str = "inode/directory";

/// File name extensions and their MIME types, for files whose type the operating system did
/// not report. Lower case, sorted by extension.
const MIME_TYPES: &[(&str, &str)] = &[
    ("7z", "application/x-7z-compressed"),
    ("aac", "audio/aac"),
    ("ai", "application/illustrator"),
    ("avi", "video/x-msvideo"),
    ("avif", "image/avif"),
    ("bmp", "image/bmp"),
    ("bz2", "application/x-bzip2"),
    ("c", "text/x-csrc"),
    ("cpp", "text/x-c++src"),
    ("css", "text/css"),
    ("csv", "text/csv"),
    ("doc", "application/msword"),
    (
        "docx",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    ),
    ("epub", "application/epub+zip"),
    ("flac", "audio/flac"),
    ("gif", "image/gif"),
    ("go", "text/x-go"),
    ("gz", "application/gzip"),
    ("h", "text/x-chdr"),
    ("heic", "image/heic"),
    ("htm", "text/html"),
    ("html", "text/html"),
    ("ico", "image/vnd.microsoft.icon"),
    ("ini", "text/plain"),
    ("java", "text/x-java"),
    ("jpeg", "image/jpeg"),
    ("jpg", "image/jpeg"),
    ("js", "text/javascript"),
    ("json", "application/json"),
    ("key", "application/vnd.apple.keynote"),
    ("log", "text/x-log"),
    ("m4a", "audio/mp4"),
    ("md", "text/markdown"),
    ("mkv", "video/x-matroska"),
    ("mov", "video/quicktime"),
    ("mp3", "audio/mpeg"),
    ("mp4", "video/mp4"),
    ("numbers", "application/vnd.apple.numbers"),
    ("odp", "application/vnd.oasis.opendocument.presentation"),
    ("ods", "application/vnd.oasis.opendocument.spreadsheet"),
    ("odt", "application/vnd.oasis.opendocument.text"),
    ("oga", "audio/ogg"),
    ("ogg", "audio/ogg"),
    ("ogv", "video/ogg"),
    ("pages", "application/vnd.apple.pages"),
    ("pdf", "application/pdf"),
    ("png", "image/png"),
    ("ppt", "application/vnd.ms-powerpoint"),
    (
        "pptx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    ),
    ("psd", "image/vnd.adobe.photoshop"),
    ("py", "text/x-python"),
    ("rar", "application/vnd.rar"),
    ("rs", "text/rust"),
    ("rtf", "application/rtf"),
    ("sh", "application/x-shellscript"),
    ("svg", "image/svg+xml"),
    ("tar", "application/x-tar"),
    ("tif", "image/tiff"),
    ("tiff", "image/tiff"),
    ("toml", "application/toml"),
    ("ts", "text/x-typescript"),
    ("tsx", "text/x-typescript"),
    ("txt", "text/plain"),
    ("wav", "audio/wav"),
    ("webm", "video/webm"),
    ("webp", "image/webp"),
    ("xls", "application/vnd.ms-excel"),
    (
        "xlsx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    ),
    ("xml", "application/xml"),
    ("xz", "application/x-xz"),
    ("yaml", "application/yaml"),
    ("yml", "application/yaml"),
    ("zip", "application/zip"),
    ("zst", "application/zstd"),
];

/// The MIME type of a file, guessed from its name's extension, or `None` for extensions
/// this table does not know. Folders are not detected; check the file system for those.
pub fn guess_mime_type(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    MIME_TYPES
        .binary_search_by(|(known, _)| (*known).cmp(extension.as_str()))
        .ok()
        .map(|index| MIME_TYPES[index].1)
}

/// The icon the file manager shows for a file or folder, as a PNG of `size_px` square.
/// `mime_type` is the file's type when known; it saves a guess.
///
/// - macOS: `NSWorkspace iconForFile:`.
/// - Windows: the shell's image factory, which shows thumbnails' icons as Explorer does.
/// - Linux: the MIME type's icon from the icon theme (`application-pdf`), then the generic
///   icon of its media type (`text-x-generic`), as the freedesktop icon naming spec
///   describes; `folder` for folders.
///
/// Returns `Ok(None)` when there is no icon.
pub fn load_icon(path: &Path, mime_type: Option<&str>, size_px: u32) -> Result<Option<Vec<u8>>> {
    if cfg!(any(target_os = "macos", windows)) {
        let _ = mime_type;
        return crate::apps::load_icon(&IconRef::System(path.to_path_buf()), size_px);
    }
    let mime_type = if path.is_dir() {
        Some(FOLDER_MIME_TYPE)
    } else {
        mime_type.or_else(|| guess_mime_type(path))
    };
    for name in icon_names(mime_type) {
        if let Some(png) = crate::apps::load_icon(&IconRef::Themed(name), size_px)? {
            return Ok(Some(png));
        }
    }
    Ok(None)
}

/// Icon theme names for a MIME type, most specific first.
fn icon_names(mime_type: Option<&str>) -> Vec<String> {
    let mut names = Vec::new();
    match mime_type {
        Some(FOLDER_MIME_TYPE) => names.push("folder".to_owned()),
        Some(mime_type) => {
            names.push(mime_type.replace('/', "-"));
            let media = mime_type.split('/').next().unwrap_or_default();
            names.push(match media {
                "audio" | "font" | "image" | "text" | "video" => format!("{media}-x-generic"),
                _ => "application-x-generic".to_owned(),
            });
        }
        None => {}
    }
    names.push("text-x-generic".to_owned());
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mime_table_is_sorted_for_binary_search() {
        assert!(MIME_TYPES.windows(2).all(|pair| pair[0].0 < pair[1].0));
        assert!(
            MIME_TYPES
                .iter()
                .all(|(extension, _)| extension.chars().all(|c| !c.is_ascii_uppercase()))
        );
    }

    #[test]
    fn guesses_types_from_extensions() {
        assert_eq!(
            guess_mime_type(Path::new("/a/Report.PDF")),
            Some("application/pdf")
        );
        assert_eq!(guess_mime_type(Path::new("photo.jpeg")), Some("image/jpeg"));
        assert_eq!(guess_mime_type(Path::new("README")), None);
        assert_eq!(guess_mime_type(Path::new("x.unknown")), None);
    }

    #[test]
    fn icon_names_go_from_specific_to_generic() {
        assert_eq!(
            icon_names(Some("application/pdf")),
            ["application-pdf", "application-x-generic", "text-x-generic"]
        );
        assert_eq!(
            icon_names(Some("image/png")),
            ["image-png", "image-x-generic", "text-x-generic"]
        );
        assert_eq!(
            icon_names(Some(FOLDER_MIME_TYPE)),
            ["folder", "text-x-generic"]
        );
        assert_eq!(icon_names(None), ["text-x-generic"]);
    }
}
