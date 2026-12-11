//! Image helpers shared by the platform icon loaders.

use std::io::Cursor;
use std::path::Path;

use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat};

use crate::{Error, Result};

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Loads an icon file and returns it as PNG scaled to fit `size` × `size`.
///
/// PNG works everywhere, SVG on Linux. Other formats (XPM, ICO) yield `Ok(None)`.
pub(crate) fn load_file(path: &Path, size: u32) -> Result<Option<Vec<u8>>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(Error::io(path, err)),
    };
    if bytes.starts_with(PNG_SIGNATURE) {
        return png_to_size(&bytes, size).map(Some);
    }
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match extension.as_deref() {
        #[cfg(target_os = "linux")]
        Some("svg" | "svgz") => super::linux::render_svg(&bytes, size).map(Some),
        _ => Ok(None),
    }
}

/// Re-encodes PNG data so it fits `size` × `size`. Returns the input unchanged if it already
/// has that size.
pub(crate) fn png_to_size(png: &[u8], size: u32) -> Result<Vec<u8>> {
    let image = image::load_from_memory_with_format(png, ImageFormat::Png)
        .map_err(|err| Error::Icon(format!("cannot decode PNG: {err}")))?;
    if image.width() == size && image.height() == size {
        return Ok(png.to_vec());
    }
    encode_png(&fit(image, size))
}

/// Scales an image to fit `size` × `size`, keeping its aspect ratio.
pub(crate) fn fit(image: DynamicImage, size: u32) -> DynamicImage {
    if image.width() == size && image.height() == size {
        image
    } else {
        image.resize(size, size, FilterType::Lanczos3)
    }
}

/// Encodes an image as PNG.
pub(crate) fn encode_png(image: &DynamicImage) -> Result<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    image
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|err| Error::Icon(format!("cannot encode PNG: {err}")))?;
    Ok(out.into_inner())
}

/// Builds a PNG from tightly packed, straight-alpha RGBA pixels.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn rgba_to_png(width: u32, height: u32, rgba: Vec<u8>, size: u32) -> Result<Vec<u8>> {
    let buffer = image::RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| Error::Icon("pixel buffer has the wrong length".into()))?;
    encode_png(&fit(DynamicImage::ImageRgba8(buffer), size))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_png(width: u32, height: u32) -> Vec<u8> {
        let image = image::RgbaImage::from_pixel(width, height, image::Rgba([200, 10, 10, 255]));
        encode_png(&DynamicImage::ImageRgba8(image)).expect("encode")
    }

    fn dimensions(png: &[u8]) -> (u32, u32) {
        let image = image::load_from_memory(png).expect("decode");
        (image.width(), image.height())
    }

    #[test]
    fn resizes_png_to_requested_size() {
        let out = png_to_size(&sample_png(128, 128), 32).expect("resize");
        assert_eq!(dimensions(&out), (32, 32));
    }

    #[test]
    fn keeps_aspect_ratio() {
        let out = png_to_size(&sample_png(64, 32), 32).expect("resize");
        assert_eq!(dimensions(&out), (32, 16));
    }

    #[test]
    fn returns_matching_png_unchanged() {
        let png = sample_png(16, 16);
        assert_eq!(png_to_size(&png, 16).expect("resize"), png);
    }

    #[test]
    fn load_file_handles_missing_and_unknown_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(
            load_file(&dir.path().join("missing.png"), 16).expect("load"),
            None
        );
        let xpm = dir.path().join("icon.xpm");
        std::fs::write(&xpm, "/* XPM */").expect("write");
        assert_eq!(load_file(&xpm, 16).expect("load"), None);
        let png = dir.path().join("icon.png");
        std::fs::write(&png, sample_png(48, 48)).expect("write");
        let out = load_file(&png, 24).expect("load").expect("some");
        assert_eq!(dimensions(&out), (24, 24));
    }

    #[test]
    fn rgba_to_png_checks_buffer_length() {
        assert!(rgba_to_png(2, 2, vec![0; 3], 2).is_err());
        let out = rgba_to_png(2, 2, vec![255; 16], 4).expect("png");
        assert_eq!(dimensions(&out), (4, 4));
    }
}
