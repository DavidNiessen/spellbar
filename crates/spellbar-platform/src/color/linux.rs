//! Linux: the desktop portal's color picker on Wayland, the root window's pixels on X11.

use std::collections::HashMap;

use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat, ImageOrder, VisualClass};
use zbus::zvariant::{OwnedValue, Value};

use super::{Capture, Rgb};
use crate::clipboard::is_wayland;
use crate::{Error, Result};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";

pub(super) fn pick() -> Result<Option<Rgb>> {
    if !is_wayland() {
        return Err(Error::unsupported(
            "X11 has no color picker of its own; the app draws one",
        ));
    }
    portal_pick().map_err(|error| match error {
        // No portal, or one without the Screenshot interface (some wlroots setups).
        zbus::Error::MethodError(name, _, _)
            if name.as_str() == "org.freedesktop.DBus.Error.ServiceUnknown"
                || name.as_str() == "org.freedesktop.DBus.Error.UnknownMethod"
                || name.as_str() == "org.freedesktop.DBus.Error.UnknownInterface" =>
        {
            Error::unsupported("the desktop portal offers no color picker")
        }
        other => Error::os("xdg-desktop-portal PickColor", other),
    })
}

/// Asks the portal for a color and waits for the answer on the request object, which the
/// portal names after the connection and a token of ours. The answer's `color` is three
/// doubles from 0 to 1.
fn portal_pick() -> zbus::Result<Option<Rgb>> {
    let connection = zbus::blocking::Connection::session()?;
    let sender = connection
        .unique_name()
        .map(|name| name.trim_start_matches(':').replace('.', "_"))
        .ok_or_else(|| zbus::Error::Failure("the session bus gave no name".into()))?;
    let token = format!("spellbar_color_{}", std::process::id());
    let request_path = format!("{PORTAL_PATH}/request/{sender}/{token}");
    // Listen before asking, so a quick answer is not missed.
    let request = zbus::blocking::Proxy::new(
        &connection,
        PORTAL,
        request_path,
        "org.freedesktop.portal.Request",
    )?;
    let mut responses = request.receive_signal("Response")?;
    let mut options: HashMap<&str, Value<'_>> = HashMap::new();
    options.insert("handle_token", Value::from(token.as_str()));
    connection.call_method(
        Some(PORTAL),
        PORTAL_PATH,
        Some("org.freedesktop.portal.Screenshot"),
        "PickColor",
        &("", options),
    )?;
    let Some(message) = responses.next() else {
        return Ok(None);
    };
    let (response, results): (u32, HashMap<String, OwnedValue>) = message.body().deserialize()?;
    // 1: the user cancelled; 2: the portal failed in another way.
    if response != 0 {
        return Ok(None);
    }
    let Some(color) = results.get("color") else {
        return Ok(None);
    };
    let (r, g, b): (f64, f64, f64) = color.try_clone()?.try_into()?;
    Ok(Some(Rgb {
        r: unit_to_byte(r),
        g: unit_to_byte(g),
        b: unit_to_byte(b),
    }))
}

fn unit_to_byte(value: f64) -> u8 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255 first"
    )]
    let byte = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    byte
}

fn x11(what: &str, err: impl std::fmt::Display) -> Error {
    Error::Os {
        api: "X11",
        message: format!("{what}: {err}"),
    }
}

pub(super) fn capture(x: i32, y: i32, width: u32, height: u32) -> Result<Capture> {
    if is_wayland() {
        return Err(Error::unsupported(
            "Wayland does not let applications read the screen",
        ));
    }
    let (conn, screen) = x11rb::connect(None).map_err(|err| {
        Error::unsupported(format!("reading the screen needs an X display: {err}"))
    })?;
    let setup = conn.setup();
    let root = setup
        .roots
        .get(screen)
        .ok_or_else(|| x11("find the screen", "no such screen"))?;
    let narrow = |value: i32| i16::try_from(value).map_err(|_| x11("capture", "out of range"));
    let size = |value: u32| u16::try_from(value).map_err(|_| x11("capture", "too large"));
    let image = conn
        .get_image(
            ImageFormat::Z_PIXMAP,
            root.root,
            narrow(x)?,
            narrow(y)?,
            size(width)?,
            size(height)?,
            u32::MAX,
        )
        .map_err(|err| x11("capture the screen", err))?
        .reply()
        .map_err(|err| x11("capture the screen", err))?;
    let visual = root
        .allowed_depths
        .iter()
        .flat_map(|depth| &depth.visuals)
        .find(|visual| visual.visual_id == image.visual)
        .filter(|visual| {
            matches!(
                visual.class,
                VisualClass::TRUE_COLOR | VisualClass::DIRECT_COLOR
            )
        })
        .ok_or_else(|| Error::unsupported("the screen does not use true color"))?;
    let bits_per_pixel = setup
        .pixmap_formats
        .iter()
        .find(|format| format.depth == image.depth)
        .map(|format| format.bits_per_pixel);
    if bits_per_pixel != Some(32) {
        return Err(Error::unsupported(format!(
            "screens with {} bits per pixel",
            bits_per_pixel.unwrap_or(0)
        )));
    }
    let masks = (visual.red_mask, visual.green_mask, visual.blue_mask);
    let lsb = setup.image_byte_order == ImageOrder::LSB_FIRST;
    let rgba = if masks == (0x00ff_0000, 0x0000_ff00, 0x0000_00ff) && lsb {
        super::bgrx_to_rgba(image.data)
    } else {
        convert(&image.data, masks, lsb)
    };
    let expected = usize::try_from(u64::from(width) * u64::from(height) * 4).unwrap_or(0);
    if rgba.len() < expected {
        return Err(x11("capture the screen", "the image is too short"));
    }
    Ok(Capture {
        width,
        height,
        rgba,
    })
}

/// 32-bit pixels with any channel masks and byte order as RGBA.
fn convert(data: &[u8], (red, green, blue): (u32, u32, u32), lsb: bool) -> Vec<u8> {
    let channel = |pixel: u32, mask: u32| -> u8 {
        if mask == 0 {
            return 0;
        }
        let value = (pixel & mask) >> mask.trailing_zeros();
        let max = mask >> mask.trailing_zeros();
        #[allow(clippy::cast_possible_truncation, reason = "scaled to 0..=255")]
        let byte = (u64::from(value) * 255 / u64::from(max)) as u8;
        byte
    };
    data.chunks_exact(4)
        .flat_map(|bytes| {
            let bytes = [bytes[0], bytes[1], bytes[2], bytes[3]];
            let pixel = if lsb {
                u32::from_le_bytes(bytes)
            } else {
                u32::from_be_bytes(bytes)
            };
            [
                channel(pixel, red),
                channel(pixel, green),
                channel(pixel, blue),
                255,
            ]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_other_masks_and_byte_orders() {
        // 0xRRGGBBXX big-endian with 8-bit channels at the top.
        let data = [0x11, 0x22, 0x33, 0x00];
        assert_eq!(
            convert(&data, (0xff00_0000, 0x00ff_0000, 0x0000_ff00), false),
            [0x11, 0x22, 0x33, 255]
        );
        // 10-bit channels (30-bit depth).
        let pixel: u32 = (1023 << 20) | (512 << 10);
        assert_eq!(
            convert(
                &pixel.to_le_bytes(),
                (0x3ff0_0000, 0x000f_fc00, 0x0000_03ff),
                true
            ),
            [255, 127, 0, 255]
        );
    }

    #[test]
    fn scales_portal_colors() {
        assert_eq!(unit_to_byte(1.0), 255);
        assert_eq!(unit_to_byte(0.5), 128);
        assert_eq!(unit_to_byte(-1.0), 0);
    }
}
