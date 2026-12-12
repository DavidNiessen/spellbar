//! Previews of files (FILE-2): a detail view with the file's metadata and, for images, text
//! and folders, a look at what is inside.
//!
//! Images are shown through the app's `media:` scheme, like clipboard images: a view never
//! names a path in a URL. Instead [`register_image`] hands out a token for a path, and the app
//! serves `media:file/<token>` with [`preview_image`]. Only the most recent tokens are kept, so
//! the webview can only load images that a view showed lately.

use std::collections::VecDeque;
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use spellbar_core::protocol::{DetailView, Metadata, View};
use spellbar_core::{ActionContext, ActionError, Outcome, ViewController};
use spellbar_platform::files::FileKind;

use super::actions::{self, FileHost, Place, Target};
use crate::format::{absolute_time, format_bytes};

/// Tokens kept for images that views showed.
const MAX_TOKENS: usize = 512;
/// Largest image file shown.
pub const MAX_IMAGE_BYTES: u64 = 32 * 1024 * 1024;
/// How much of a text file is read for its preview.
const TEXT_BYTES: usize = 32 * 1024;
/// Lines of text shown at most.
const TEXT_LINES: usize = 400;
/// Entries of a folder listed at most.
const FOLDER_ENTRIES: usize = 50;

/// Image types the webview shows, by extension, with their MIME types.
const IMAGE_TYPES: &[(&str, &str)] = &[
    ("apng", "image/apng"),
    ("avif", "image/avif"),
    ("bmp", "image/bmp"),
    ("gif", "image/gif"),
    ("ico", "image/vnd.microsoft.icon"),
    ("jpeg", "image/jpeg"),
    ("jpg", "image/jpeg"),
    ("png", "image/png"),
    ("svg", "image/svg+xml"),
    ("webp", "image/webp"),
];

static TOKENS: Mutex<VecDeque<(String, PathBuf)>> = Mutex::new(VecDeque::new());
static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

/// The MIME type of an image the webview can show, by the file's extension.
fn image_type(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    IMAGE_TYPES
        .iter()
        .find(|(known, _)| *known == extension)
        .map(|(_, mime_type)| *mime_type)
}

/// The `media:` path of an image preview of `path`, or `None` if it is not an image the bar
/// can show (or is too large).
pub(crate) fn register_image(path: &Path) -> Option<String> {
    image_type(path)?;
    let size = fs::metadata(path).ok()?.len();
    if size == 0 || size > MAX_IMAGE_BYTES {
        return None;
    }
    let mut tokens = TOKENS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((token, _)) = tokens.iter().find(|(_, known)| known == path) {
        return Some(format!("file/{token}"));
    }
    let token = format!("{:x}", NEXT_TOKEN.fetch_add(1, Ordering::Relaxed));
    tokens.push_back((token.clone(), path.to_path_buf()));
    if tokens.len() > MAX_TOKENS {
        tokens.pop_front();
    }
    Some(format!("file/{token}"))
}

/// The file and MIME type behind a `media:file/<token>` path, for the app's scheme handler.
/// `None` for unknown tokens.
pub fn preview_image(token: &str) -> Option<(PathBuf, &'static str)> {
    let tokens = TOKENS.lock().unwrap_or_else(PoisonError::into_inner);
    let (_, path) = tokens.iter().find(|(known, _)| known == token)?;
    Some((path.clone(), image_type(path)?))
}

/// Label and value pairs about a file or folder: where it is, its kind, size and times.
pub(crate) fn metadata(path: &Path, folder: &str, is_dir: bool) -> Vec<Metadata> {
    let label = |title: &str, text: String| Metadata::Label {
        title: title.into(),
        text,
    };
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let kind = FileKind::guess(path, is_dir);
    let mut metadata = vec![
        label("Name", name),
        label("Where", folder.to_owned()),
        label(
            "Kind",
            match spellbar_platform::files::guess_mime_type(path) {
                Some(mime_type) if !is_dir => format!("{} ({mime_type})", kind.label()),
                _ => kind.label().into(),
            },
        ),
    ];
    let Ok(meta) = fs::symlink_metadata(path) else {
        return metadata;
    };
    if meta.file_type().is_symlink() {
        if let Ok(target) = fs::read_link(path) {
            metadata.push(label("Link To", target.to_string_lossy().into_owned()));
        }
    } else if meta.is_file() {
        metadata.push(label("Size", format_bytes(meta.len())));
    }
    let time = |time: std::io::Result<std::time::SystemTime>| {
        time.ok()
            .and_then(|time| jiff::Timestamp::try_from(time).ok())
            .map(|time| absolute_time(time.as_millisecond()))
    };
    metadata.push(Metadata::Separator);
    if let Some(created) = time(meta.created()) {
        metadata.push(label("Created", created));
    }
    if let Some(modified) = time(meta.modified()) {
        metadata.push(label("Modified", modified));
    }
    metadata
}

/// The image of an image file, as Markdown.
pub(crate) fn image_markdown(path: &Path) -> Option<String> {
    register_image(path).map(|media| format!("![Preview](media:{media})"))
}

/// The first lines of a text file, as a Markdown code block. `None` for binary files.
fn text_markdown(path: &Path) -> Option<String> {
    let mut buffer = Vec::with_capacity(TEXT_BYTES);
    fs::File::open(path)
        .ok()?
        .take(TEXT_BYTES as u64)
        .read_to_end(&mut buffer)
        .ok()?;
    if buffer.contains(&0) {
        return None;
    }
    let text = match std::str::from_utf8(&buffer) {
        Ok(text) => text,
        // A character cut off at the end of what was read.
        Err(err) if err.error_len().is_none() => {
            std::str::from_utf8(&buffer[..err.valid_up_to()]).ok()?
        }
        Err(_) => return None,
    };
    if text.trim().is_empty() {
        return Some("*Empty file*".into());
    }
    let full = buffer.len() < TEXT_BYTES;
    let mut lines: Vec<&str> = text.lines().take(TEXT_LINES).collect();
    let truncated = !full || text.lines().nth(TEXT_LINES).is_some();
    if truncated && !full {
        // The last line read may be cut off.
        lines.pop();
    }
    let body = lines.join("\n");
    let fence = "`".repeat(longest_run(&body, '`').max(2) + 1);
    let language = path
        .extension()
        .and_then(|extension| extension.to_str())
        .filter(|extension| extension.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mut markdown = format!("{fence}{language}\n{body}\n{fence}");
    if truncated {
        markdown.push_str("\n\n*Only the beginning is shown.*");
    }
    Some(markdown)
}

/// The entries of a folder, folders first, as a Markdown code block.
fn folder_markdown(path: &Path) -> Option<String> {
    let mut entries: Vec<(bool, String)> = fs::read_dir(path)
        .ok()?
        .flatten()
        .map(|entry| {
            let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
            (!is_dir, entry.file_name().to_string_lossy().into_owned())
        })
        .collect();
    if entries.is_empty() {
        return Some("*Empty folder*".into());
    }
    entries.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
    });
    let total = entries.len();
    let mut body: Vec<String> = entries
        .into_iter()
        .take(FOLDER_ENTRIES)
        .map(|(is_file, name)| if is_file { name } else { format!("{name}/") })
        .collect();
    if total > FOLDER_ENTRIES {
        body.push(format!("… and {} more", total - FOLDER_ENTRIES));
    }
    let body = body.join("\n");
    let fence = "`".repeat(longest_run(&body, '`').max(2) + 1);
    let items = if total == 1 {
        "1 item".to_owned()
    } else {
        format!("{total} items")
    };
    Some(format!("**{items}**\n\n{fence}\n{body}\n{fence}"))
}

fn longest_run(text: &str, of: char) -> usize {
    let (mut longest, mut current) = (0, 0);
    for c in text.chars() {
        current = if c == of { current + 1 } else { 0 };
        longest = longest.max(current);
    }
    longest
}

/// The preview of a file or folder: what it holds, as far as the bar can show it.
pub(crate) fn preview_markdown(target: &Target) -> String {
    if target.is_dir {
        return folder_markdown(&target.path).unwrap_or_default();
    }
    if let Some(image) = image_markdown(&target.path) {
        return image;
    }
    let kind = FileKind::guess(&target.path, false);
    let maybe_text = matches!(kind, FileKind::Document | FileKind::Code | FileKind::Other);
    maybe_text
        .then(|| text_markdown(&target.path))
        .flatten()
        .unwrap_or_else(|| "*No preview available*".into())
}

/// The preview screen of one file or folder.
pub(crate) struct PreviewView {
    host: Arc<dyn FileHost>,
    target: Target,
}

impl std::fmt::Debug for PreviewView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreviewView")
            .field("target", &self.target)
            .finish_non_exhaustive()
    }
}

impl PreviewView {
    pub(crate) fn new(host: Arc<dyn FileHost>, target: Target) -> Self {
        Self { host, target }
    }
}

impl ViewController for PreviewView {
    fn title(&self) -> String {
        self.target.name()
    }

    fn render(&mut self, _query: &str) -> View {
        let folder = self
            .target
            .path
            .parent()
            .map(|parent| super::display_folder(parent, std::env::home_dir().as_deref()))
            .unwrap_or_default();
        DetailView {
            markdown: preview_markdown(&self.target),
            metadata: metadata(&self.target.path, &folder, self.target.is_dir),
            actions: actions::actions(self.target.is_dir, false, self.host.services()),
            loading: false,
        }
        .into()
    }

    fn perform(
        &mut self,
        _item_id: &str,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        actions::perform(&self.host, &self.target, action_id, context, Place::View)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previews_text_with_a_safe_fence() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("notes.md");
        fs::write(&file, "# Title\n```rust\nfn main() {}\n```\n").expect("write");
        let markdown = text_markdown(&file).expect("text");
        assert!(
            markdown.starts_with("````md\n# Title\n```rust"),
            "{markdown}"
        );
        assert!(markdown.ends_with("```\n````"), "{markdown}");

        let binary = dir.path().join("data.bin");
        fs::write(&binary, [0u8, 159, 146, 150]).expect("write");
        assert!(text_markdown(&binary).is_none());

        let long = dir.path().join("long.txt");
        fs::write(&long, "line\n".repeat(10_000)).expect("write");
        let markdown = text_markdown(&long).expect("text");
        assert!(markdown.ends_with("*Only the beginning is shown.*"));
        assert!(markdown.lines().count() < TEXT_LINES + 5);
    }

    #[test]
    fn lists_folders_first() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::create_dir(dir.path().join("b-folder")).expect("mkdir");
        fs::write(dir.path().join("A.txt"), "x").expect("write");
        let target = Target {
            path: dir.path().to_path_buf(),
            is_dir: true,
        };
        assert_eq!(
            preview_markdown(&target),
            "**2 items**\n\n```\nb-folder/\nA.txt\n```"
        );
    }

    #[test]
    fn images_get_tokens_for_the_media_scheme() {
        let dir = tempfile::tempdir().expect("tempdir");
        let image = dir.path().join("photo.PNG");
        fs::write(&image, b"\x89PNG not really").expect("write");
        let media = register_image(&image).expect("an image");
        assert_eq!(
            register_image(&image),
            Some(media.clone()),
            "tokens are reused"
        );
        let token = media.strip_prefix("file/").expect("file path");
        assert_eq!(preview_image(token), Some((image.clone(), "image/png")));
        assert_eq!(preview_image("unknown"), None);
        assert!(register_image(&dir.path().join("missing.png")).is_none());
        fs::write(dir.path().join("empty.png"), b"").expect("write");
        assert!(register_image(&dir.path().join("empty.png")).is_none());
        let text = dir.path().join("a.txt");
        fs::write(&text, "x").expect("write");
        assert!(register_image(&text).is_none());
        assert!(
            preview_markdown(&Target {
                path: image,
                is_dir: false
            })
            .starts_with("![Preview](media:file/")
        );
    }

    #[test]
    fn metadata_has_size_and_times() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("report.pdf");
        fs::write(&file, vec![b'x'; 2048]).expect("write");
        let metadata = metadata(&file, "~/Documents", false);
        let labels: Vec<(&str, &str)> = metadata
            .iter()
            .filter_map(|entry| match entry {
                Metadata::Label { title, text } => Some((title.as_str(), text.as_str())),
                _ => None,
            })
            .collect();
        assert!(labels.contains(&("Name", "report.pdf")));
        assert!(labels.contains(&("Where", "~/Documents")));
        assert!(labels.contains(&("Kind", "Document (application/pdf)")));
        assert!(labels.contains(&("Size", "2.0 KB")));
        assert!(labels.iter().any(|(title, _)| *title == "Modified"));
    }
}
