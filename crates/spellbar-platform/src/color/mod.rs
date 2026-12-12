//! Picking a color from anywhere on the screen (COLOR-1).
//!
//! Where the system has a color picker of its own, [`pick`] runs it:
//!
//! | | [`pick`] | [`capture`] |
//! | --- | --- | --- |
//! | macOS | `NSColorSampler`: the system loupe, which needs no Screen Recording permission | not needed |
//! | Wayland | the desktop portal's `Screenshot.PickColor`, where the portal offers it | not possible |
//! | X11 | [`Error::Unsupported`]: the app draws its own loupe | `GetImage` on the root window |
//! | Windows | [`Error::Unsupported`]: the app draws its own loupe | GDI `BitBlt` from the screen |
//!
//! Elsewhere the app captures the screen with [`capture`] and shows the picture in a window
//! of its own with a magnifier, where the user clicks the pixel they want.
//!
//! [`Error::Unsupported`]: crate::Error::Unsupported

use crate::Result;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
pub(crate) mod macos;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod unsupported;
#[cfg(windows)]
mod win;

#[cfg(target_os = "linux")]
use linux as sys;
#[cfg(target_os = "macos")]
use macos as sys;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
use unsupported as sys;
#[cfg(windows)]
use win as sys;

/// An opaque sRGB color, 8 bits per channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
}

/// A picture of part of the screen.
#[derive(Clone, PartialEq, Eq)]
pub struct Capture {
    /// Width in physical pixels.
    pub width: u32,
    /// Height in physical pixels.
    pub height: u32,
    /// The pixels, row by row from the top, four bytes each: red, green, blue, 255.
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for Capture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Capture")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

impl Capture {
    /// The color of the pixel at `x`, `y` (from the top left), `None` outside the picture.
    pub fn pixel(&self, x: u32, y: u32) -> Option<Rgb> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let index =
            usize::try_from((u64::from(y) * u64::from(self.width) + u64::from(x)) * 4).ok()?;
        let pixel = self.rgba.get(index..index + 3)?;
        Some(Rgb {
            r: pixel[0],
            g: pixel[1],
            b: pixel[2],
        })
    }
}

/// Runs the system's own color picker and waits for the user: `Some` color they picked,
/// `None` when they cancelled.
///
/// Fails with [`Error::Unsupported`](crate::Error::Unsupported) where the system has none
/// that applications can use (Windows, X11, Wayland without the portal); the app then
/// [captures](capture) the screen and draws its own picker. Blocks until the user is done;
/// call it off the main thread.
pub fn pick() -> Result<Option<Rgb>> {
    sys::pick()
}

/// Captures the rectangle of the screen at `x`, `y` (physical pixels from the top left of
/// the virtual screen) of `width` × `height` pixels.
///
/// Fails with [`Error::Unsupported`](crate::Error::Unsupported) on macOS, which picks with
/// the system loupe instead, and on Wayland, which does not let applications read the screen.
pub fn capture(x: i32, y: i32, width: u32, height: u32) -> Result<Capture> {
    if width == 0 || height == 0 {
        return Ok(Capture {
            width: 0,
            height: 0,
            rgba: Vec::new(),
        });
    }
    sys::capture(x, y, width, height)
}

/// Turns pixels of 4 bytes in blue, green, red, unused order (X11 `ZPixmap` with 24-bit
/// depth in least-significant-byte order, Windows 32-bit DIBs) into [`Capture::rgba`].
#[cfg(any(target_os = "linux", windows, test))]
fn bgrx_to_rgba(mut pixels: Vec<u8>) -> Vec<u8> {
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_pixels_and_converts_bgrx() {
        let capture = Capture {
            width: 2,
            height: 2,
            rgba: bgrx_to_rgba(vec![
                1, 2, 3, 0, 4, 5, 6, 0, //
                7, 8, 9, 0, 10, 11, 12, 0,
            ]),
        };
        assert_eq!(capture.pixel(0, 0), Some(Rgb { r: 3, g: 2, b: 1 }));
        assert_eq!(
            capture.pixel(1, 1),
            Some(Rgb {
                r: 12,
                g: 11,
                b: 10
            })
        );
        assert_eq!(capture.rgba[3], 255);
        assert_eq!(capture.pixel(2, 0), None);
        assert_eq!(capture.pixel(0, 2), None);
    }

    #[test]
    fn an_empty_rectangle_is_an_empty_capture() {
        let capture = capture(0, 0, 0, 10).expect("nothing to capture");
        assert_eq!((capture.width, capture.height), (0, 0));
    }
}
