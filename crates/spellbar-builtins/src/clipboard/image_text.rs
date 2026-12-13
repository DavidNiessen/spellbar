//! What copied images say (CLIP-3): their text, through the system's text recognition, and
//! the QR codes in them, decoded here with `rqrr`. Both are stored with the clip, encrypted
//! like the image, so image clips are found by their words and can be copied as text.

use std::io::Cursor;

/// Format of the text recognised in an image clip (empty when it holds none).
pub const RECOGNIZED: &str = "text/plain;recognized";
/// Format of the QR codes found in an image clip, one per line (empty when there are none).
/// Its presence also says the image was looked at.
pub const QR_CODES: &str = "text/plain;qr";

/// Longest side QR codes are looked for at; larger images are scaled down first.
const QR_MAX_SIDE: u32 = 2048;

/// Recognises text in images; the app gives the system's engine, tests their own.
pub trait TextRecognizer: Send + Sync {
    /// Whether text can be recognised now.
    fn available(&self) -> bool;
    /// The text in a PNG image.
    ///
    /// # Errors
    ///
    /// When recognition fails; the message is for the log.
    fn recognize_png(&self, png: &[u8]) -> Result<String, String>;
}

/// The system's text recognition ([`spellbar_platform::ocr`]).
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemTextRecognizer;

impl TextRecognizer for SystemTextRecognizer {
    fn available(&self) -> bool {
        spellbar_platform::ocr::status().available
    }

    fn recognize_png(&self, png: &[u8]) -> Result<String, String> {
        spellbar_platform::ocr::recognize_png(png).map_err(|error| error.to_string())
    }
}

/// The contents of the QR codes in a PNG image, in the order they were found, each once.
pub fn qr_codes(png: &[u8]) -> Vec<String> {
    let Ok(image) =
        image::ImageReader::with_format(Cursor::new(png), image::ImageFormat::Png).decode()
    else {
        return Vec::new();
    };
    let mut gray = image.to_luma8();
    let longest = gray.width().max(gray.height());
    if longest > QR_MAX_SIDE {
        let scale = f64::from(QR_MAX_SIDE) / f64::from(longest);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "scaled down from a u32"
        )]
        let side = |length: u32| ((f64::from(length) * scale) as u32).max(1);
        gray = image::imageops::resize(
            &gray,
            side(gray.width()),
            side(gray.height()),
            image::imageops::FilterType::Triangle,
        );
    }
    let (width, height) = (gray.width() as usize, gray.height() as usize);
    let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(width, height, |x, y| {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "inside the image's u32 size"
        )]
        gray.get_pixel(x as u32, y as u32).0[0]
    });
    let mut codes: Vec<String> = Vec::new();
    for grid in prepared.detect_grids() {
        if let Ok((_, content)) = grid.decode() {
            let content = content.trim().to_owned();
            if !content.is_empty() && !codes.contains(&content) {
                codes.push(content);
            }
        }
    }
    codes
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A PNG with a QR code of `text`, with a quiet zone, eight pixels per module.
    pub(crate) fn qr_png(text: &str) -> Vec<u8> {
        let code = qrcode::QrCode::new(text.as_bytes()).expect("encode");
        let modules = code.width();
        let colors = code.to_colors();
        let scale = 8;
        let side = u32::try_from((modules + 8) * scale).expect("small");
        let mut image = image::GrayImage::from_pixel(side, side, image::Luma([255]));
        for (index, color) in colors.iter().enumerate() {
            if *color != qrcode::Color::Dark {
                continue;
            }
            let (x, y) = ((index % modules + 4) * scale, (index / modules + 4) * scale);
            for dy in 0..scale {
                for dx in 0..scale {
                    let px = u32::try_from(x + dx).expect("small");
                    let py = u32::try_from(y + dy).expect("small");
                    image.put_pixel(px, py, image::Luma([0]));
                }
            }
        }
        let mut png = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("encode");
        png
    }

    #[test]
    fn reads_qr_codes() {
        assert_eq!(
            qr_codes(&qr_png("https://example.org/menu")),
            ["https://example.org/menu"]
        );
        assert_eq!(qr_codes(&qr_png("WIFI:S:Home;T:WPA;P:secret;;")).len(), 1);
        let blank = {
            let image = image::GrayImage::from_pixel(64, 64, image::Luma([255]));
            let mut png = Vec::new();
            image
                .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
                .expect("encode");
            png
        };
        assert!(qr_codes(&blank).is_empty());
        assert!(qr_codes(b"not a png").is_empty());
    }
}
