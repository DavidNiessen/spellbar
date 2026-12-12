//! What kind of file an entry is, for labels and the kind filter.

use std::path::Path;

/// The kinds the list tells apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum FileKind {
    Folder,
    Document,
    Image,
    Audio,
    Video,
    Archive,
    Code,
    Other,
}

/// Extensions of source code and configuration, which MIME types describe poorly (many are
/// `text/plain` or `application/octet-stream`).
const CODE_EXTENSIONS: &[&str] = &[
    "c", "cc", "cpp", "cs", "css", "go", "h", "hpp", "java", "js", "json", "jsx", "kt", "lua",
    "php", "py", "rb", "rs", "scss", "sh", "sql", "swift", "toml", "ts", "tsx", "xml", "yaml",
    "yml", "zig",
];

const ARCHIVE_TYPES: &[&str] = &[
    "application/gzip",
    "application/vnd.rar",
    "application/x-7z-compressed",
    "application/x-bzip2",
    "application/x-compressed-tar",
    "application/x-rar",
    "application/x-tar",
    "application/x-xz",
    "application/zip",
    "application/zstd",
];

/// Document types outside `text/`, by prefix.
const DOCUMENT_TYPES: &[&str] = &[
    "application/epub",
    "application/msword",
    "application/pdf",
    "application/rtf",
    "application/vnd.apple.keynote",
    "application/vnd.apple.numbers",
    "application/vnd.apple.pages",
    "application/vnd.ms-",
    "application/vnd.oasis.opendocument",
    "application/vnd.openxmlformats-officedocument",
];

impl FileKind {
    /// The kind of `path`, given whether it is a folder and its MIME type if known.
    pub(crate) fn of(path: &Path, is_dir: bool, mime_type: Option<&str>) -> Self {
        if is_dir {
            return Self::Folder;
        }
        let extension = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        if extension
            .as_deref()
            .is_some_and(|e| CODE_EXTENSIONS.contains(&e))
        {
            return Self::Code;
        }
        let Some(mime_type) = mime_type else {
            return Self::Other;
        };
        let (media, _) = mime_type.split_once('/').unwrap_or((mime_type, ""));
        match media {
            "image" => Self::Image,
            "audio" => Self::Audio,
            "video" => Self::Video,
            "text" => Self::Document,
            "inode" if mime_type == glinto_platform::files::FOLDER_MIME_TYPE => Self::Folder,
            _ if ARCHIVE_TYPES.contains(&mime_type) => Self::Archive,
            _ if DOCUMENT_TYPES.iter().any(|t| mime_type.starts_with(t)) => Self::Document,
            _ => Self::Other,
        }
    }

    /// The kind, for the detail pane.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Folder => "Folder",
            Self::Document => "Document",
            Self::Image => "Image",
            Self::Audio => "Audio",
            Self::Video => "Video",
            Self::Archive => "Archive",
            Self::Code => "Code",
            Self::Other => "File",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(path: &str, mime_type: Option<&str>) -> FileKind {
        FileKind::of(Path::new(path), false, mime_type)
    }

    #[test]
    fn kinds_come_from_mime_types_and_extensions() {
        assert_eq!(FileKind::of(Path::new("/a"), true, None), FileKind::Folder);
        assert_eq!(kind("/a", Some("inode/directory")), FileKind::Folder);
        assert_eq!(kind("/a.png", Some("image/png")), FileKind::Image);
        assert_eq!(kind("/a.txt", Some("text/plain")), FileKind::Document);
        assert_eq!(kind("/a.pdf", Some("application/pdf")), FileKind::Document);
        assert_eq!(
            kind(
                "/a.docx",
                Some("application/vnd.openxmlformats-officedocument.wordprocessingml.document")
            ),
            FileKind::Document
        );
        assert_eq!(kind("/a.zip", Some("application/zip")), FileKind::Archive);
        assert_eq!(kind("/a.mp3", Some("audio/mpeg")), FileKind::Audio);
        assert_eq!(kind("/a.mkv", Some("video/x-matroska")), FileKind::Video);
        assert_eq!(kind("/main.RS", Some("text/rust")), FileKind::Code);
        assert_eq!(kind("/a.json", Some("application/json")), FileKind::Code);
        assert_eq!(
            kind("/a.bin", Some("application/octet-stream")),
            FileKind::Other
        );
        assert_eq!(kind("/a", None), FileKind::Other);
        assert!(CODE_EXTENSIONS.windows(2).all(|pair| pair[0] < pair[1]));
    }
}
