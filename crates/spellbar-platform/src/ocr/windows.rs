//! Text recognition with `Windows.Media.Ocr`: an `OcrEngine` for the languages of the user's
//! profile. Windows installs the OCR component of each display language; an engine for none
//! of them means that no OCR language is installed.

use std::path::Path;

use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat, BitmapTransform,
    ColorManagementMode, ExifOrientationMode, SoftwareBitmap,
};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::{DataWriter, IRandomAccessStream, InMemoryRandomAccessStream};
use windows::Storage::{FileAccessMode, StorageFile};
use windows::core::{HSTRING, Interface as _};

use super::OcrStatus;
use crate::{Error, Result};

const ENGINE: &str = "Windows OCR";

fn failed(error: &windows::core::Error) -> Error {
    Error::os("Windows.Media.Ocr", error.message())
}

fn engine() -> windows::core::Result<OcrEngine> {
    OcrEngine::TryCreateFromUserProfileLanguages()
}

pub(super) fn status() -> OcrStatus {
    match engine() {
        Ok(_) => OcrStatus::available(ENGINE),
        Err(error) => {
            log::debug!("no OCR engine: {error}");
            OcrStatus::unavailable(
                ENGINE,
                "Windows has no text recognition for your languages. Add the Optical \
                 character recognition feature of a language in Settings › Time & language › \
                 Language & region.",
            )
        }
    }
}

pub(super) fn recognize_file(path: &Path) -> Result<String> {
    let path = std::path::absolute(path).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let stream = (|| {
        StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str()))?
            .join()?
            .OpenAsync(FileAccessMode::Read)?
            .join()
    })()
    .map_err(|error| failed(&error))?;
    recognize_stream(&stream)
}

pub(super) fn recognize_png(png: &[u8]) -> Result<String> {
    let stream = (|| {
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream)?;
        writer.WriteBytes(png)?;
        writer.StoreAsync()?.join()?;
        writer.DetachStream()?;
        stream.Seek(0)?;
        stream.cast::<IRandomAccessStream>()
    })()
    .map_err(|error| failed(&error))?;
    recognize_stream(&stream)
}

fn recognize_stream(stream: &IRandomAccessStream) -> Result<String> {
    (|| {
        let engine = engine()?;
        let bitmap = decode(stream, OcrEngine::MaxImageDimension()?)?;
        let result = engine.RecognizeAsync(&bitmap)?.join()?;
        let mut lines = Vec::new();
        for line in result.Lines()? {
            lines.push(line.Text()?.to_string_lossy());
        }
        Ok(lines.join("\n"))
    })()
    .map_err(|error| failed(&error))
}

/// The image, scaled down to fit `max` pixels on its longer side, which is all the engine
/// reads.
fn decode(stream: &IRandomAccessStream, max: u32) -> windows::core::Result<SoftwareBitmap> {
    let decoder = BitmapDecoder::CreateAsync(stream)?.join()?;
    let (width, height) = (
        decoder.OrientedPixelWidth()?,
        decoder.OrientedPixelHeight()?,
    );
    let transform = BitmapTransform::new()?;
    let longest = width.max(height);
    if longest > max && max > 0 {
        let scale = f64::from(max) / f64::from(longest);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "scaled down from a u32, at least one pixel"
        )]
        let scaled = |side: u32| ((f64::from(side) * scale).floor() as u32).max(1);
        transform.SetScaledWidth(scaled(decoder.PixelWidth()?))?;
        transform.SetScaledHeight(scaled(decoder.PixelHeight()?))?;
        transform.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
    }
    decoder
        .GetSoftwareBitmapTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Premultiplied,
            &transform,
            ExifOrientationMode::RespectExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )?
        .join()
}
