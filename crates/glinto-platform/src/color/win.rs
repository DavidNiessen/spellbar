//! Windows: the screen's pixels through GDI. Windows has no system color picker that
//! applications can call, so the app draws its own over a capture.

use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap,
    CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, HGDIOBJ,
    ReleaseDC, SRCCOPY, SelectObject,
};

use super::{Capture, Rgb};
use crate::{Error, Result};

pub(super) fn pick() -> Result<Option<Rgb>> {
    Err(Error::unsupported(
        "Windows has no color picker of its own; the app draws one",
    ))
}

/// Copies the rectangle from the screen into a 32-bit top-down DIB. The process is
/// per-monitor DPI aware (the app's manifest), so coordinates are physical pixels.
pub(super) fn capture(x: i32, y: i32, width: u32, height: u32) -> Result<Capture> {
    let w = i32::try_from(width).map_err(|_| Error::os("capture", "too wide"))?;
    let h = i32::try_from(height).map_err(|_| Error::os("capture", "too tall"))?;
    let len = usize::try_from(u64::from(width) * u64::from(height) * 4)
        .map_err(|_| Error::os("capture", "too large"))?;
    let mut pixels = vec![0u8; len];
    // SAFETY: every handle is checked, used only here and released on every path; the
    // buffer is as large as the bitmap GetDIBits fills.
    unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            return Err(Error::os("GetDC", "no screen device context"));
        }
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let result = (|| {
            if memory.is_invalid() || bitmap.is_invalid() {
                return Err(Error::os("CreateCompatibleBitmap", "out of GDI resources"));
            }
            let previous = SelectObject(memory, HGDIOBJ(bitmap.0));
            BitBlt(memory, 0, 0, w, h, Some(screen), x, y, SRCCOPY | CAPTUREBLT)
                .map_err(|error| Error::os("BitBlt", error))?;
            SelectObject(memory, previous);
            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: u32::try_from(size_of::<BITMAPINFOHEADER>()).unwrap_or(40),
                    biWidth: w,
                    // Negative: rows from the top.
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..BITMAPINFOHEADER::default()
                },
                ..BITMAPINFO::default()
            };
            let lines = GetDIBits(
                memory,
                bitmap,
                0,
                height,
                Some(pixels.as_mut_ptr().cast()),
                &raw mut info,
                DIB_RGB_COLORS,
            );
            if lines == 0 {
                return Err(Error::os("GetDIBits", "no lines copied"));
            }
            Ok(())
        })();
        if !bitmap.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
        }
        if !memory.is_invalid() {
            let _ = DeleteDC(memory);
        }
        ReleaseDC(None, screen);
        result?;
    }
    Ok(Capture {
        width,
        height,
        rgba: super::bgrx_to_rgba(pixels),
    })
}
