//! Which files the content index reads, by extension.

/// A family of files the content index reads; the user turns each on or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContentKind {
    /// Plain text and Markdown, and other prose formats that are text.
    Text,
    /// Source code, configuration and data files that are text.
    Code,
    /// PDF documents.
    Pdf,
    /// Word processor documents, spreadsheets and presentations: Office Open XML and
    /// `OpenDocument`.
    Office,
    /// Images and screenshots, read by text recognition (FILE-5).
    Image,
}

impl ContentKind {
    /// Every kind.
    pub const ALL: [Self; 5] = [Self::Text, Self::Code, Self::Pdf, Self::Office, Self::Image];

    /// The name in the settings file: `text`, `code`, `pdf`, `office`, `images`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Code => "code",
            Self::Pdf => "pdf",
            Self::Office => "office",
            Self::Image => "images",
        }
    }

    /// The kind named `name` in the settings file.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }

    /// The kind of a file by its folded (lower-case) name, if the index reads it.
    pub fn of(folded_name: &str) -> Option<Self> {
        if TEXT_DOTFILES.contains(&folded_name) {
            return Some(Self::Text);
        }
        let (stem, ext) = folded_name.rsplit_once('.')?;
        if stem.is_empty() {
            return None;
        }
        if TEXT.contains(&ext) {
            Some(Self::Text)
        } else if CODE.contains(&ext) {
            Some(Self::Code)
        } else if ext == "pdf" {
            Some(Self::Pdf)
        } else if OFFICE.contains(&ext) {
            Some(Self::Office)
        } else if IMAGE.contains(&ext) {
            Some(Self::Image)
        } else {
            None
        }
    }
}

const TEXT: &[&str] = &[
    "txt", "text", "md", "markdown", "mdown", "mkd", "rst", "adoc", "asciidoc", "org", "tex",
    "log", "csv", "tsv", "rtf", "eml", "srt", "vtt", "nfo",
];

/// Dot files that are text, read although their name is only an extension.
const TEXT_DOTFILES: &[&str] = &[".bashrc", ".zshrc", ".profile", ".gitconfig", ".vimrc"];

const CODE: &[&str] = &[
    "rs",
    "c",
    "h",
    "cc",
    "cpp",
    "cxx",
    "hpp",
    "hh",
    "m",
    "mm",
    "swift",
    "go",
    "java",
    "kt",
    "kts",
    "scala",
    "groovy",
    "gradle",
    "cs",
    "fs",
    "vb",
    "py",
    "pyi",
    "rb",
    "php",
    "pl",
    "pm",
    "lua",
    "r",
    "jl",
    "dart",
    "js",
    "mjs",
    "cjs",
    "jsx",
    "ts",
    "mts",
    "cts",
    "tsx",
    "vue",
    "svelte",
    "astro",
    "html",
    "htm",
    "xhtml",
    "css",
    "scss",
    "sass",
    "less",
    "sh",
    "bash",
    "zsh",
    "fish",
    "ps1",
    "psm1",
    "bat",
    "cmd",
    "sql",
    "graphql",
    "gql",
    "proto",
    "json",
    "jsonc",
    "json5",
    "yaml",
    "yml",
    "toml",
    "ini",
    "cfg",
    "conf",
    "properties",
    "env",
    "xml",
    "xsd",
    "xsl",
    "svg",
    "plist",
    "cmake",
    "mk",
    "dockerfile",
    "tf",
    "hcl",
    "nix",
    "zig",
    "nim",
    "ex",
    "exs",
    "erl",
    "hrl",
    "hs",
    "elm",
    "clj",
    "cljs",
    "edn",
    "lisp",
    "el",
    "scm",
    "ml",
    "mli",
    "sol",
    "v",
    "sv",
    "vhd",
    "asm",
    "s",
    "ipynb",
    "bib",
];

const OFFICE: &[&str] = &[
    "docx", "docm", "dotx", "xlsx", "xlsm", "xltx", "pptx", "pptm", "potx", "odt", "ott", "ods",
    "ots", "odp", "otp",
];

/// Images text recognition reads. HEIC only where the system decodes it.
#[cfg(target_os = "macos")]
const IMAGE: &[&str] = &[
    "png", "jpg", "jpeg", "tif", "tiff", "bmp", "gif", "webp", "heic", "heif",
];
#[cfg(not(target_os = "macos"))]
const IMAGE: &[&str] = &["png", "jpg", "jpeg", "tif", "tiff", "bmp", "gif", "webp"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_kinds_by_extension() {
        assert_eq!(ContentKind::of("notes.md"), Some(ContentKind::Text));
        assert_eq!(ContentKind::of("main.rs"), Some(ContentKind::Code));
        assert_eq!(ContentKind::of("report.pdf"), Some(ContentKind::Pdf));
        assert_eq!(ContentKind::of("budget.xlsx"), Some(ContentKind::Office));
        assert_eq!(ContentKind::of("letter.odt"), Some(ContentKind::Office));
        assert_eq!(ContentKind::of("screenshot.png"), Some(ContentKind::Image));
        assert_eq!(ContentKind::of(".bashrc"), Some(ContentKind::Text));
        assert_eq!(ContentKind::of(".png"), None);
        assert_eq!(ContentKind::of("movie.mp4"), None);
        assert_eq!(ContentKind::of("README"), None);
        for kind in ContentKind::ALL {
            assert_eq!(ContentKind::parse(kind.as_str()), Some(kind));
        }
    }
}
