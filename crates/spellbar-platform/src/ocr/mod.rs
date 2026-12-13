//! Recognising text in images (FILE-5, CLIP-3) with the engine the operating system offers.
//!
//! | System | Engine | How |
//! | --- | --- | --- |
//! | macOS | Vision | `VNRecognizeTextRequest`, accurate level with language correction |
//! | Windows | `Windows.Media.Ocr` | `OcrEngine` for the user's profile languages |
//! | Linux | Tesseract, when installed | the `tesseract` program, in the user's languages that are installed |
//!
//! [`status`] says whether text can be recognised and, when it cannot, why (Tesseract is not
//! installed, Windows has no OCR language). Recognition blocks for up to a few seconds, so
//! callers run it on a worker thread.

#[cfg(any(target_os = "linux", test))]
mod tesseract_langs;
// Draws text into a PNG for the Tesseract tests; only the Linux engine is tested on images.
#[cfg(all(test, target_os = "linux"))]
mod test_image;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

use std::path::Path;

use crate::Result;

/// Largest image file read for recognition, in bytes.
pub const MAX_IMAGE_BYTES: u64 = 32 * 1024 * 1024;

/// Whether text can be recognised, and with what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcrStatus {
    /// The engine's name for the user: "Vision", "Windows OCR", "Tesseract".
    pub engine: &'static str,
    /// Text can be recognised.
    pub available: bool,
    /// Why it cannot, for the user, with what to do about it.
    pub problem: Option<String>,
}

impl OcrStatus {
    #[cfg_attr(
        not(any(target_os = "linux", windows)),
        expect(dead_code, reason = "only engines that can be missing use it")
    )]
    pub(crate) fn unavailable(engine: &'static str, problem: impl Into<String>) -> Self {
        Self {
            engine,
            available: false,
            problem: Some(problem.into()),
        }
    }

    #[cfg_attr(
        not(any(target_os = "linux", target_os = "macos", windows)),
        expect(dead_code, reason = "no engine on this system")
    )]
    pub(crate) fn available(engine: &'static str) -> Self {
        Self {
            engine,
            available: true,
            problem: None,
        }
    }
}

/// Whether this computer can recognise text. Cheap after the first call, which may start a
/// program (Linux); call it off the UI thread.
pub fn status() -> OcrStatus {
    #[cfg(target_os = "linux")]
    {
        linux::status()
    }
    #[cfg(target_os = "macos")]
    {
        OcrStatus::available("Vision")
    }
    #[cfg(windows)]
    {
        windows::status()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        OcrStatus {
            engine: "OCR",
            available: false,
            problem: Some("This system has no text recognition.".into()),
        }
    }
}

/// The text in the image file at `path` (PNG, JPEG, TIFF, BMP, GIF and, where the system reads
/// them, HEIC and WebP), lines separated by `\n`; empty when it holds none.
///
/// # Errors
///
/// When no engine is available, the file cannot be read or is too large, or recognition fails.
pub fn recognize_file(path: &Path) -> Result<String> {
    let size = std::fs::metadata(path)
        .map_err(|source| crate::Error::Io {
            path: path.to_path_buf(),
            source,
        })?
        .len();
    if size > MAX_IMAGE_BYTES {
        return Err(crate::Error::Unsupported(format!(
            "text recognition of images larger than {} MB",
            MAX_IMAGE_BYTES / 1024 / 1024
        )));
    }
    #[cfg(target_os = "linux")]
    {
        linux::recognize(linux::Input::File(path)).map(|text| tidy(&text))
    }
    #[cfg(target_os = "macos")]
    {
        macos::recognize_file(path).map(|text| tidy(&text))
    }
    #[cfg(windows)]
    {
        windows::recognize_file(path).map(|text| tidy(&text))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        Err(crate::Error::Unsupported("text recognition".into()))
    }
}

/// The text in a PNG image, such as a copied one; empty when it holds none.
///
/// # Errors
///
/// When no engine is available, the image is too large or recognition fails.
pub fn recognize_png(png: &[u8]) -> Result<String> {
    if u64::try_from(png.len()).unwrap_or(u64::MAX) > MAX_IMAGE_BYTES {
        return Err(crate::Error::Unsupported(
            "text recognition of images this large".into(),
        ));
    }
    #[cfg(target_os = "linux")]
    {
        linux::recognize(linux::Input::Png(png)).map(|text| tidy(&text))
    }
    #[cfg(target_os = "macos")]
    {
        macos::recognize_png(png).map(|text| tidy(&text))
    }
    #[cfg(windows)]
    {
        windows::recognize_png(png).map(|text| tidy(&text))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = png;
        Err(crate::Error::Unsupported("text recognition".into()))
    }
}

/// Recognised text cleaned up: lines trimmed, runs of empty lines (Tesseract separates blocks
/// with them) made one, form feeds and other control characters dropped.
pub fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut blank = false;
    for line in text.lines() {
        let line: String = line
            .chars()
            .filter(|c| !c.is_control() || *c == '\t')
            .collect();
        let line = line.trim();
        if line.is_empty() {
            blank = !out.is_empty();
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
            if blank {
                out.push('\n');
            }
        }
        blank = false;
        out.push_str(line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tidies_recognised_text() {
        assert_eq!(
            tidy("  Invoice 42 \n\n\n Total: 12 EUR\n\u{c}\n"),
            "Invoice 42\n\nTotal: 12 EUR"
        );
        assert_eq!(tidy("\n \n"), "");
        assert_eq!(tidy("one\ntwo"), "one\ntwo");
    }
}
