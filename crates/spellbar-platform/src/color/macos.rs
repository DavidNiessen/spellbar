//! macOS: the system color sampler, the loupe the system's own color panel uses. It reads
//! the screen on the app's behalf, so no Screen Recording permission is needed.

use std::sync::Mutex;
use std::sync::mpsc;

use block2::RcBlock;
use objc2_app_kit::{NSColor, NSColorSampler, NSColorSpace};

use super::{Capture, Rgb};
use crate::main_thread::on_main_thread;
use crate::{Error, Result};

pub(super) fn pick() -> Result<Option<Rgb>> {
    let (sender, receiver) = mpsc::channel::<Option<Rgb>>();
    on_main_thread(move |_mtm| {
        let sampler = NSColorSampler::new();
        // The handler runs once, on the main thread, with nil when the user pressed Escape.
        // It keeps the sampler alive until then.
        let keep = sampler.clone();
        let sender = Mutex::new(Some(sender));
        let handler = RcBlock::new(move |color: *mut NSColor| {
            let _ = &keep;
            // SAFETY: the sampler hands over a valid color or nil.
            let color = unsafe { color.as_ref() };
            let picked = color.and_then(to_srgb);
            if let Some(sender) = sender
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take()
            {
                let _ = sender.send(picked);
            }
        });
        // SAFETY: the handler has the signature the method expects.
        unsafe { sampler.showSamplerWithSelectionHandler(&handler) };
    })?;
    receiver
        .recv()
        .map_err(|_| Error::os("NSColorSampler", "the sampler closed without an answer"))
}

/// The color in sRGB, 8 bits per channel.
pub(crate) fn to_srgb(color: &NSColor) -> Option<Rgb> {
    let srgb = color.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())?;
    let byte = |value: f64| {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to 0..=255 first"
        )]
        let byte = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
        byte
    };
    Some(Rgb {
        r: byte(srgb.redComponent()),
        g: byte(srgb.greenComponent()),
        b: byte(srgb.blueComponent()),
    })
}

pub(super) fn capture(_x: i32, _y: i32, _width: u32, _height: u32) -> Result<Capture> {
    Err(Error::unsupported(
        "macOS picks colors with the system sampler",
    ))
}
