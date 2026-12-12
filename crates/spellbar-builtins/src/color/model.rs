//! Colors: reading CSS color syntax, converting to the formats designers and developers paste,
//! and WCAG contrast.
//!
//! [`Color::parse`] reads hex (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`), `rgb()`/`rgba()`,
//! `hsl()`/`hsla()` and `oklch()` in both the comma and the space syntax, with an alpha after
//! a comma or a slash, and the CSS named colors. [`Color::parse_notation`] leaves out the
//! names, for places where a plain word must not count as a color (clipboard history).
//! Colors are 8-bit sRGB; OKLCH outside the sRGB gamut is clipped.

use std::fmt::Write as _;

/// An 8-bit sRGB color with alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Color {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
    /// Alpha, 255 opaque.
    pub a: u8,
}

/// A way to write a color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    /// `#ff8800`.
    Hex,
    /// `rgb(255, 136, 0)`.
    Rgb,
    /// `hsl(32, 100%, 50%)`.
    Hsl,
    /// `oklch(74.42% 0.1812 56.46)`.
    Oklch,
    /// `Color(red: 1.000, green: 0.533, blue: 0.000)`.
    SwiftUi,
    /// `--color-orange: #ff8800;`.
    CssVariable,
}

impl Format {
    /// Every format, in the order views list them.
    pub const ALL: [Self; 6] = [
        Self::Hex,
        Self::Rgb,
        Self::Hsl,
        Self::Oklch,
        Self::SwiftUi,
        Self::CssVariable,
    ];

    /// Stable identifier, used in action IDs: `"hex"`.
    pub fn id(self) -> &'static str {
        match self {
            Self::Hex => "hex",
            Self::Rgb => "rgb",
            Self::Hsl => "hsl",
            Self::Oklch => "oklch",
            Self::SwiftUi => "swiftui",
            Self::CssVariable => "css-variable",
        }
    }

    /// The format with this [`id`](Self::id).
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|format| format.id() == id)
    }

    /// Name for the user: `"HEX"`.
    pub fn title(self) -> &'static str {
        match self {
            Self::Hex => "HEX",
            Self::Rgb => "RGB",
            Self::Hsl => "HSL",
            Self::Oklch => "OKLCH",
            Self::SwiftUi => "SwiftUI",
            Self::CssVariable => "CSS Variable",
        }
    }
}

impl Color {
    /// An opaque color.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// Reads any color syntax listed in the module documentation, names included.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        Self::parse_notation(text).or_else(|| named(text))
    }

    /// Reads hex and the functional notations, but not names.
    pub fn parse_notation(text: &str) -> Option<Self> {
        let text = text.trim();
        if let Some(hex) = text.strip_prefix('#') {
            return parse_hex(hex);
        }
        let lower = text.to_ascii_lowercase();
        let (function, rest) = lower.split_once('(')?;
        let inner = rest.strip_suffix(')')?;
        let (values, alpha) = arguments(inner)?;
        let alpha = match alpha {
            Some(alpha) => parse_alpha(alpha)?,
            None => 255,
        };
        let color = match function.trim() {
            "rgb" | "rgba" => {
                let channel = |value: &str| -> Option<u8> {
                    match value.strip_suffix('%') {
                        Some(percent) => unit_to_byte(percent.parse::<f64>().ok()? / 100.0),
                        None => value.parse().ok(),
                    }
                };
                Self::rgb(
                    channel(values[0])?,
                    channel(values[1])?,
                    channel(values[2])?,
                )
            }
            "hsl" | "hsla" => {
                let hue = parse_hue(values[0])?;
                let saturation = percent(values[1])?;
                let lightness = percent(values[2])?;
                from_hsl(hue, saturation, lightness)
            }
            "oklch" => {
                let lightness = match values[0].strip_suffix('%') {
                    Some(percent) => percent.parse::<f64>().ok()? / 100.0,
                    None => values[0].parse::<f64>().ok()?,
                };
                let chroma = match values[1].strip_suffix('%') {
                    // 100% is 0.4.
                    Some(percent) => percent.parse::<f64>().ok()? / 100.0 * 0.4,
                    None => values[1].parse::<f64>().ok()?,
                };
                let hue = parse_hue(values[2])?;
                if !(0.0..=1.0).contains(&lightness) || chroma < 0.0 {
                    return None;
                }
                from_oklch(lightness, chroma, hue)
            }
            _ => return None,
        };
        Some(Self { a: alpha, ..color })
    }

    /// `#ff8800`, or `#ff880080` when not opaque.
    pub fn hex(self) -> String {
        let mut hex = format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b);
        if self.a != 255 {
            let _ = write!(hex, "{:02x}", self.a);
        }
        hex
    }

    /// The CSS name of exactly this color, if it has one.
    pub fn name(self) -> Option<&'static str> {
        if self.a != 255 {
            return None;
        }
        let value = u32::from(self.r) << 16 | u32::from(self.g) << 8 | u32::from(self.b);
        NAMES
            .iter()
            .find(|(_, v)| *v == value)
            .map(|(name, _)| *name)
    }

    /// Hue in degrees, saturation and lightness from 0 to 1.
    pub fn hsl(self) -> (f64, f64, f64) {
        let [r, g, b] = [self.r, self.g, self.b].map(|c| f64::from(c) / 255.0);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let lightness = f64::midpoint(max, min);
        let delta = max - min;
        // Which channel is largest, decided on the bytes, where equality is exact.
        let largest = self.r.max(self.g).max(self.b);
        if largest == self.r.min(self.g).min(self.b) {
            return (0.0, 0.0, lightness);
        }
        let saturation = delta / (1.0 - (2.0 * lightness - 1.0).abs());
        let hue = if largest == self.r {
            ((g - b) / delta).rem_euclid(6.0)
        } else if largest == self.g {
            (b - r) / delta + 2.0
        } else {
            (r - g) / delta + 4.0
        } * 60.0;
        (hue, saturation, lightness)
    }

    /// OKLCH: lightness from 0 to 1, chroma, hue in degrees.
    #[allow(
        clippy::many_single_char_names,
        reason = "the variable names of the published formulas"
    )]
    pub fn oklch(self) -> (f64, f64, f64) {
        let [r, g, b] = [self.r, self.g, self.b].map(|c| to_linear(f64::from(c) / 255.0));
        let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
        let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
        let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
        let lightness = 0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s;
        let a = 1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s;
        let b = 0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s;
        let chroma = a.hypot(b);
        let hue = if chroma < 1e-4 {
            0.0
        } else {
            b.atan2(a).to_degrees().rem_euclid(360.0)
        };
        (lightness, chroma, hue)
    }

    /// Relative luminance (WCAG 2), from 0 for black to 1 for white.
    pub fn luminance(self) -> f64 {
        let [r, g, b] = [self.r, self.g, self.b].map(|c| to_linear(f64::from(c) / 255.0));
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// WCAG contrast ratio with `other`, from 1 to 21.
    pub fn contrast(self, other: Self) -> f64 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// The color written in `format`.
    pub fn format(self, format: Format) -> String {
        let alpha = f64::from(self.a) / 255.0;
        let opaque = self.a == 255;
        match format {
            Format::Hex => self.hex(),
            Format::Rgb if opaque => format!("rgb({}, {}, {})", self.r, self.g, self.b),
            Format::Rgb => format!(
                "rgba({}, {}, {}, {})",
                self.r,
                self.g,
                self.b,
                trim_number(alpha, 2)
            ),
            Format::Hsl => {
                let (h, s, l) = self.hsl();
                let (h, s, l) = (
                    trim_number(h, 1),
                    trim_number(s * 100.0, 1),
                    trim_number(l * 100.0, 1),
                );
                if opaque {
                    format!("hsl({h}, {s}%, {l}%)")
                } else {
                    format!("hsla({h}, {s}%, {l}%, {})", trim_number(alpha, 2))
                }
            }
            Format::Oklch => {
                let (l, c, h) = self.oklch();
                let body = format!(
                    "{}% {} {}",
                    trim_number(l * 100.0, 2),
                    trim_number(c, 4),
                    trim_number(h, 2)
                );
                if opaque {
                    format!("oklch({body})")
                } else {
                    format!("oklch({body} / {})", trim_number(alpha, 2))
                }
            }
            Format::SwiftUi => {
                let [r, g, b] = [self.r, self.g, self.b].map(|c| f64::from(c) / 255.0);
                let mut text = format!("Color(red: {r:.3}, green: {g:.3}, blue: {b:.3}");
                if !opaque {
                    let _ = write!(text, ", opacity: {alpha:.3}");
                }
                text.push(')');
                text
            }
            Format::CssVariable => {
                let name = self.name().unwrap_or("custom");
                format!("--color-{name}: {};", self.hex())
            }
        }
    }
}

/// Rounds to at most `decimals` places, without trailing zeros: `32.0` → `"32"`.
fn trim_number(value: f64, decimals: usize) -> String {
    let text = format!("{value:.decimals$}");
    let text = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    };
    if text == "-0" { "0".into() } else { text }
}

fn parse_hex(hex: &str) -> Option<Color> {
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let digits: Vec<u8> = match hex.len() {
        3 | 4 => hex
            .chars()
            .map(|c| u8::from_str_radix(&format!("{c}{c}"), 16).ok())
            .collect::<Option<_>>()?,
        6 | 8 => (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
            .collect::<Option<_>>()?,
        _ => return None,
    };
    Some(Color {
        r: digits[0],
        g: digits[1],
        b: digits[2],
        a: digits.get(3).copied().unwrap_or(255),
    })
}

/// Three values and an optional alpha, separated by commas, spaces or a slash.
fn arguments(inner: &str) -> Option<([&str; 3], Option<&str>)> {
    let (main, slash_alpha) = match inner.split_once('/') {
        Some((main, alpha)) => (main, Some(alpha.trim())),
        None => (inner, None),
    };
    let parts: Vec<&str> = main
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|part| !part.is_empty())
        .collect();
    match (parts.as_slice(), slash_alpha) {
        ([a, b, c], alpha) => Some(([a, b, c], alpha)),
        ([a, b, c, alpha], None) => Some(([a, b, c], Some(alpha))),
        _ => None,
    }
}

fn parse_alpha(text: &str) -> Option<u8> {
    let value = match text.strip_suffix('%') {
        Some(percent) => percent.parse::<f64>().ok()? / 100.0,
        None => text.parse::<f64>().ok()?,
    };
    unit_to_byte(value)
}

/// A value from 0 to 1 as a byte; `None` outside that range.
fn unit_to_byte(value: f64) -> Option<u8> {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the value is checked to be in 0..=1, so the product is in 0..=255"
    )]
    (0.0..=1.0)
        .contains(&value)
        .then(|| (value * 255.0).round() as u8)
}

fn percent(text: &str) -> Option<f64> {
    let value = text.strip_suffix('%').unwrap_or(text).parse::<f64>().ok()? / 100.0;
    (0.0..=1.0).contains(&value).then_some(value)
}

/// Degrees, with an optional `deg` or `turn` unit.
fn parse_hue(text: &str) -> Option<f64> {
    let degrees = if let Some(deg) = text.strip_suffix("deg") {
        deg.parse::<f64>().ok()?
    } else if let Some(turn) = text.strip_suffix("turn") {
        turn.parse::<f64>().ok()? * 360.0
    } else {
        text.parse::<f64>().ok()?
    };
    degrees.is_finite().then(|| degrees.rem_euclid(360.0))
}

#[allow(
    clippy::many_single_char_names,
    reason = "the variable names of the published formulas"
)]
fn from_hsl(hue: f64, saturation: f64, lightness: f64) -> Color {
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let section = hue / 60.0;
    let x = chroma * (1.0 - (section.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match section {
        s if s < 1.0 => (chroma, x, 0.0),
        s if s < 2.0 => (x, chroma, 0.0),
        s if s < 3.0 => (0.0, chroma, x),
        s if s < 4.0 => (0.0, x, chroma),
        s if s < 5.0 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let m = lightness - chroma / 2.0;
    Color::rgb(clip(r + m), clip(g + m), clip(b + m))
}

#[allow(
    clippy::many_single_char_names,
    reason = "the variable names of the published formulas"
)]
fn from_oklch(lightness: f64, chroma: f64, hue: f64) -> Color {
    let (a, b) = (
        chroma * hue.to_radians().cos(),
        chroma * hue.to_radians().sin(),
    );
    let l = (lightness + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
    let m = (lightness - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
    let s = (lightness - 0.089_484_177_5 * a - 1.291_485_548 * b).powi(3);
    let r = 4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s;
    let g = -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s;
    let b = -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701 * s;
    Color::rgb(
        clip(from_linear(r)),
        clip(from_linear(g)),
        clip(from_linear(b)),
    )
}

fn to_linear(c: f64) -> f64 {
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn from_linear(c: f64) -> f64 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// A channel from 0 to 1 as a byte, clipped to the range.
fn clip(c: f64) -> u8 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255 first"
    )]
    let byte = (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    byte
}

fn named(text: &str) -> Option<Color> {
    let lower = text.to_ascii_lowercase();
    if lower == "transparent" {
        return Some(Color {
            r: 0,
            g: 0,
            b: 0,
            a: 0,
        });
    }
    NAMES.iter().find(|(name, _)| *name == lower).map(|(_, v)| {
        let [_, r, g, b] = v.to_be_bytes();
        Color::rgb(r, g, b)
    })
}

/// The CSS named colors. Where two names share a value (`aqua` and `cyan`, `gray` and
/// `grey`), the first is the one [`Color::name`] gives.
#[allow(
    clippy::unreadable_literal,
    reason = "CSS writes colors as six hex digits"
)]
const NAMES: &[(&str, u32)] = &[
    ("black", 0x000000),
    ("silver", 0xc0c0c0),
    ("gray", 0x808080),
    ("white", 0xffffff),
    ("maroon", 0x800000),
    ("red", 0xff0000),
    ("purple", 0x800080),
    ("fuchsia", 0xff00ff),
    ("green", 0x008000),
    ("lime", 0x00ff00),
    ("olive", 0x808000),
    ("yellow", 0xffff00),
    ("navy", 0x000080),
    ("blue", 0x0000ff),
    ("teal", 0x008080),
    ("aqua", 0x00ffff),
    ("orange", 0xffa500),
    ("aliceblue", 0xf0f8ff),
    ("antiquewhite", 0xfaebd7),
    ("aquamarine", 0x7fffd4),
    ("azure", 0xf0ffff),
    ("beige", 0xf5f5dc),
    ("bisque", 0xffe4c4),
    ("blanchedalmond", 0xffebcd),
    ("blueviolet", 0x8a2be2),
    ("brown", 0xa52a2a),
    ("burlywood", 0xdeb887),
    ("cadetblue", 0x5f9ea0),
    ("chartreuse", 0x7fff00),
    ("chocolate", 0xd2691e),
    ("coral", 0xff7f50),
    ("cornflowerblue", 0x6495ed),
    ("cornsilk", 0xfff8dc),
    ("crimson", 0xdc143c),
    ("cyan", 0x00ffff),
    ("darkblue", 0x00008b),
    ("darkcyan", 0x008b8b),
    ("darkgoldenrod", 0xb8860b),
    ("darkgray", 0xa9a9a9),
    ("darkgreen", 0x006400),
    ("darkgrey", 0xa9a9a9),
    ("darkkhaki", 0xbdb76b),
    ("darkmagenta", 0x8b008b),
    ("darkolivegreen", 0x556b2f),
    ("darkorange", 0xff8c00),
    ("darkorchid", 0x9932cc),
    ("darkred", 0x8b0000),
    ("darksalmon", 0xe9967a),
    ("darkseagreen", 0x8fbc8f),
    ("darkslateblue", 0x483d8b),
    ("darkslategray", 0x2f4f4f),
    ("darkslategrey", 0x2f4f4f),
    ("darkturquoise", 0x00ced1),
    ("darkviolet", 0x9400d3),
    ("deeppink", 0xff1493),
    ("deepskyblue", 0x00bfff),
    ("dimgray", 0x696969),
    ("dimgrey", 0x696969),
    ("dodgerblue", 0x1e90ff),
    ("firebrick", 0xb22222),
    ("floralwhite", 0xfffaf0),
    ("forestgreen", 0x228b22),
    ("gainsboro", 0xdcdcdc),
    ("ghostwhite", 0xf8f8ff),
    ("gold", 0xffd700),
    ("goldenrod", 0xdaa520),
    ("greenyellow", 0xadff2f),
    ("grey", 0x808080),
    ("honeydew", 0xf0fff0),
    ("hotpink", 0xff69b4),
    ("indianred", 0xcd5c5c),
    ("indigo", 0x4b0082),
    ("ivory", 0xfffff0),
    ("khaki", 0xf0e68c),
    ("lavender", 0xe6e6fa),
    ("lavenderblush", 0xfff0f5),
    ("lawngreen", 0x7cfc00),
    ("lemonchiffon", 0xfffacd),
    ("lightblue", 0xadd8e6),
    ("lightcoral", 0xf08080),
    ("lightcyan", 0xe0ffff),
    ("lightgoldenrodyellow", 0xfafad2),
    ("lightgray", 0xd3d3d3),
    ("lightgreen", 0x90ee90),
    ("lightgrey", 0xd3d3d3),
    ("lightpink", 0xffb6c1),
    ("lightsalmon", 0xffa07a),
    ("lightseagreen", 0x20b2aa),
    ("lightskyblue", 0x87cefa),
    ("lightslategray", 0x778899),
    ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xb0c4de),
    ("lightyellow", 0xffffe0),
    ("limegreen", 0x32cd32),
    ("linen", 0xfaf0e6),
    ("magenta", 0xff00ff),
    ("mediumaquamarine", 0x66cdaa),
    ("mediumblue", 0x0000cd),
    ("mediumorchid", 0xba55d3),
    ("mediumpurple", 0x9370db),
    ("mediumseagreen", 0x3cb371),
    ("mediumslateblue", 0x7b68ee),
    ("mediumspringgreen", 0x00fa9a),
    ("mediumturquoise", 0x48d1cc),
    ("mediumvioletred", 0xc71585),
    ("midnightblue", 0x191970),
    ("mintcream", 0xf5fffa),
    ("mistyrose", 0xffe4e1),
    ("moccasin", 0xffe4b5),
    ("navajowhite", 0xffdead),
    ("oldlace", 0xfdf5e6),
    ("olivedrab", 0x6b8e23),
    ("orangered", 0xff4500),
    ("orchid", 0xda70d6),
    ("palegoldenrod", 0xeee8aa),
    ("palegreen", 0x98fb98),
    ("paleturquoise", 0xafeeee),
    ("palevioletred", 0xdb7093),
    ("papayawhip", 0xffefd5),
    ("peachpuff", 0xffdab9),
    ("peru", 0xcd853f),
    ("pink", 0xffc0cb),
    ("plum", 0xdda0dd),
    ("powderblue", 0xb0e0e6),
    ("rebeccapurple", 0x663399),
    ("rosybrown", 0xbc8f8f),
    ("royalblue", 0x4169e1),
    ("saddlebrown", 0x8b4513),
    ("salmon", 0xfa8072),
    ("sandybrown", 0xf4a460),
    ("seagreen", 0x2e8b57),
    ("seashell", 0xfff5ee),
    ("sienna", 0xa0522d),
    ("skyblue", 0x87ceeb),
    ("slateblue", 0x6a5acd),
    ("slategray", 0x708090),
    ("slategrey", 0x708090),
    ("snow", 0xfffafa),
    ("springgreen", 0x00ff7f),
    ("steelblue", 0x4682b4),
    ("tan", 0xd2b48c),
    ("thistle", 0xd8bfd8),
    ("tomato", 0xff6347),
    ("turquoise", 0x40e0d0),
    ("violet", 0xee82ee),
    ("wheat", 0xf5deb3),
    ("whitesmoke", 0xf5f5f5),
    ("yellowgreen", 0x9acd32),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str) -> Color {
        Color::parse(text).unwrap_or_else(|| panic!("{text} parses"))
    }

    #[test]
    fn reads_every_notation() {
        let orange = Color::rgb(255, 136, 0);
        for text in [
            "#f80",
            "#FF8800",
            "#ff8800ff",
            "rgb(255, 136, 0)",
            "rgb(255 136 0)",
            "rgb(100% 53.3% 0%)",
            "hsl(32, 100%, 50%)",
            "hsl(32deg 100% 50%)",
            "oklch(74.42% 0.1812 56.46)",
        ] {
            assert_eq!(parsed(text), orange, "{text}");
        }
        assert_eq!(parsed("rgba(255 136 0 / 50%)").a, 128);
        assert_eq!(parsed("hsla(0, 0%, 0%, 0.25)").a, 64);
        assert_eq!(parsed("#f808").hex(), "#ff880088");
        assert_eq!(parsed("RebeccaPurple"), Color::rgb(0x66, 0x33, 0x99));
        assert_eq!(parsed("transparent").a, 0);
        assert_eq!(parsed("hsl(0.5turn, 100%, 25%)"), Color::rgb(0, 128, 128));
    }

    #[test]
    fn refuses_what_is_not_a_color() {
        for text in [
            "#ff888",
            "#gg8800",
            "rgb(256,0,0)",
            "rgb(1,2)",
            "ff8800",
            "#",
            "rgb(1,2,3,4,5)",
            "hsl(0, 120%, 50%)",
            "oklch(2 0.1 30)",
            "bluish",
            "rgba(0,0,0,2)",
        ] {
            assert_eq!(Color::parse(text), None, "{text}");
        }
        assert_eq!(Color::parse_notation("red"), None);
    }

    #[test]
    fn writes_every_format() {
        let orange = Color::rgb(255, 136, 0);
        assert_eq!(orange.format(Format::Hex), "#ff8800");
        assert_eq!(orange.format(Format::Rgb), "rgb(255, 136, 0)");
        assert_eq!(orange.format(Format::Hsl), "hsl(32, 100%, 50%)");
        assert_eq!(orange.format(Format::Oklch), "oklch(74.42% 0.1812 56.46)");
        assert_eq!(
            orange.format(Format::SwiftUi),
            "Color(red: 1.000, green: 0.533, blue: 0.000)"
        );
        assert_eq!(
            orange.format(Format::CssVariable),
            "--color-custom: #ff8800;"
        );
        assert_eq!(
            Color::rgb(255, 165, 0).format(Format::CssVariable),
            "--color-orange: #ffa500;"
        );
        let translucent = Color { a: 128, ..orange };
        assert_eq!(translucent.format(Format::Rgb), "rgba(255, 136, 0, 0.5)");
        assert_eq!(translucent.format(Format::Hsl), "hsla(32, 100%, 50%, 0.5)");
        assert!(translucent.format(Format::Oklch).ends_with(" / 0.5)"));
        assert!(
            translucent
                .format(Format::SwiftUi)
                .ends_with("opacity: 0.502)")
        );
        assert_eq!(
            Color::rgb(128, 128, 128).format(Format::Oklch),
            "oklch(59.99% 0 0)"
        );
    }

    #[test]
    fn round_trips_through_oklch_and_hsl() {
        for value in (0..=0xff_ff_ffu32).step_by(0x01_37_5b) {
            let [_, red, green, blue] = value.to_be_bytes();
            let color = Color::rgb(red, green, blue);
            let (lightness, chroma, hue) = color.oklch();
            assert_eq!(from_oklch(lightness, chroma, hue), color, "{}", color.hex());
            let (hue, saturation, lightness) = color.hsl();
            assert_eq!(
                from_hsl(hue, saturation, lightness),
                color,
                "{}",
                color.hex()
            );
        }
    }

    #[test]
    fn measures_contrast() {
        let white = Color::rgb(255, 255, 255);
        let black = Color::rgb(0, 0, 0);
        assert!((white.contrast(black) - 21.0).abs() < 1e-9);
        assert!((Color::rgb(0x76, 0x76, 0x76).contrast(white) - 4.54).abs() < 0.01);
        assert_eq!(white.name(), Some("white"));
        assert_eq!(Color::rgb(0, 255, 255).name(), Some("aqua"));
    }
}
