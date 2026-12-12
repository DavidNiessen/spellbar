//! What kind of file something is, for labels and kind filters.

use std::path::Path;

/// Broad kinds of files and folders, as lists label and filter them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileKind {
    /// A folder.
    Folder,
    /// Text, PDF, office and e-book documents.
    Document,
    /// Pictures.
    Image,
    /// Sound.
    Audio,
    /// Movies.
    Video,
    /// Compressed archives.
    Archive,
    /// Source code and configuration.
    Code,
    /// Anything else.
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
    /// Every kind, in the order of their [`index`](Self::index).
    pub const ALL: [Self; 8] = [
        Self::Folder,
        Self::Document,
        Self::Image,
        Self::Audio,
        Self::Video,
        Self::Archive,
        Self::Code,
        Self::Other,
    ];

    /// The kind of `path`, given whether it is a folder and its MIME type if known.
    pub fn of(path: &Path, is_dir: bool, mime_type: Option<&str>) -> Self {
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
            "inode" if mime_type == super::FOLDER_MIME_TYPE => Self::Folder,
            _ if ARCHIVE_TYPES.contains(&mime_type) => Self::Archive,
            _ if DOCUMENT_TYPES.iter().any(|t| mime_type.starts_with(t)) => Self::Document,
            _ => Self::Other,
        }
    }

    /// The kind of `path` from its name alone: whether it is a folder and its extension,
    /// through [`guess_mime_type`](super::guess_mime_type).
    pub fn guess(path: &Path, is_dir: bool) -> Self {
        if is_dir {
            Self::Folder
        } else {
            Self::of(path, false, super::guess_mime_type(path))
        }
    }

    /// The position of the kind in [`ALL`](Self::ALL), to store it in a byte.
    pub fn index(self) -> u8 {
        match self {
            Self::Folder => 0,
            Self::Document => 1,
            Self::Image => 2,
            Self::Audio => 3,
            Self::Video => 4,
            Self::Archive => 5,
            Self::Code => 6,
            Self::Other => 7,
        }
    }

    /// The kind at `index` in [`ALL`](Self::ALL); [`Other`](Self::Other) for unknown values.
    pub fn from_index(index: u8) -> Self {
        Self::ALL
            .get(usize::from(index))
            .copied()
            .unwrap_or(Self::Other)
    }

    /// The kind as a label, such as "Document".
    pub fn label(self) -> &'static str {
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

    #[test]
    fn guesses_from_names_and_round_trips_through_bytes() {
        assert_eq!(
            FileKind::guess(Path::new("a/Photo.JPG"), false),
            FileKind::Image
        );
        assert_eq!(
            FileKind::guess(Path::new("a/photos"), true),
            FileKind::Folder
        );
        assert_eq!(
            FileKind::guess(Path::new("notes.md"), false),
            FileKind::Document
        );
        assert_eq!(
            FileKind::guess(Path::new("Makefile"), false),
            FileKind::Other
        );
        for kind in FileKind::ALL {
            assert_eq!(FileKind::from_index(kind.index()), kind);
        }
        assert_eq!(FileKind::from_index(200), FileKind::Other);
    }
}
