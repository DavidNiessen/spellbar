//! Reading the text of a file: plain text in its encoding, PDFs, Office documents and, through
//! text recognition, images.

mod office;
mod pdf;
mod rtf;
mod text;

use std::fmt;
use std::path::Path;

use crate::ContentKind;

/// Most text kept of one file, in bytes; the rest is not searched.
pub const MAX_TEXT_BYTES: usize = 1024 * 1024;

/// Recognises text in images. The app uses the system's engine ([`SystemRecognizer`]); tests
/// use their own.
pub trait Recognizer: Send + Sync {
    /// Whether text can be recognised now.
    fn available(&self) -> bool;
    /// The text in the image file at `path`.
    ///
    /// # Errors
    ///
    /// When the image cannot be read or recognition fails; the message is for the log.
    fn recognize(&self, path: &Path) -> Result<String, String>;
}

/// The operating system's text recognition ([`spellbar_platform::ocr`]).
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemRecognizer;

impl Recognizer for SystemRecognizer {
    fn available(&self) -> bool {
        spellbar_platform::ocr::status().available
    }

    fn recognize(&self, path: &Path) -> Result<String, String> {
        spellbar_platform::ocr::recognize_file(path).map_err(|error| error.to_string())
    }
}

/// Why a file's text could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtractError {
    /// The file could not be opened or read.
    Io(String),
    /// The file is not what its name says, or is damaged or encrypted.
    Unreadable(String),
    /// No text recognition is available for an image.
    NoRecognizer,
}

impl fmt::Display for ExtractError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(message) | Self::Unreadable(message) => f.write_str(message),
            Self::NoRecognizer => f.write_str("no text recognition is available"),
        }
    }
}

impl std::error::Error for ExtractError {}

/// The text of the file at `path`, read as `kind`, at most [`MAX_TEXT_BYTES`].
///
/// # Errors
///
/// When the file cannot be read or understood.
pub fn extract(
    path: &Path,
    kind: ContentKind,
    recognizer: &dyn Recognizer,
) -> Result<String, ExtractError> {
    let text = match kind {
        ContentKind::Text | ContentKind::Code => {
            let bytes = read(path)?;
            let is_rtf = path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("rtf"));
            if is_rtf {
                rtf::to_text(&bytes)
            } else {
                text::decode(&bytes)
                    .ok_or_else(|| ExtractError::Unreadable("not a text file".into()))?
            }
        }
        ContentKind::Pdf => pdf::to_text(&read(path)?)?,
        ContentKind::Office => office::to_text(path)?,
        ContentKind::Image => {
            if !recognizer.available() {
                return Err(ExtractError::NoRecognizer);
            }
            recognizer
                .recognize(path)
                .map_err(ExtractError::Unreadable)?
        }
    };
    Ok(truncate(text))
}

fn read(path: &Path) -> Result<Vec<u8>, ExtractError> {
    std::fs::read(path).map_err(|error| ExtractError::Io(error.to_string()))
}

/// `text` cut to [`MAX_TEXT_BYTES`] at a character boundary.
fn truncate(mut text: String) -> String {
    if text.len() > MAX_TEXT_BYTES {
        let mut end = MAX_TEXT_BYTES;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text
}

#[cfg(test)]
pub(crate) mod tests;
