//! Theme files (EXT-10): `theme.json`, a theme's design tokens for a light and a dark
//! appearance or one of them. JSON Schema: `schemas/theme.v1.json`.
//!
//! The app applies themes in its windows (`@spellbar/ui`'s `theme` module, which also has the
//! editor's checks and warnings); this reader holds the rules a theme must meet to be
//! installed from a marketplace or saved to the user's themes folder: its shape and bounds,
//! and the contrast below which text cannot be read (WCAG 2.2). It computes contrast the same
//! way as the app: every role painted over the panel, the panel painted over black (dark) or
//! white (light), roles a palette leaves out derived from its panel, text and accent.

use std::fmt::Write as _;

use semver::Version;
use serde::{Deserialize, Serialize};
use spellbar_plugin::PluginId;

/// Version of the theme format.
pub const THEME_FORMAT: u32 = 1;
/// The file name of a theme in a marketplace folder or the installed themes folder.
pub const THEME_FILE: &str = "theme.json";
/// The largest theme file read.
pub const MAX_THEME_BYTES: u64 = 256 * 1024;

/// A theme file that may be installed or saved, with what the store shows of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeInfo {
    /// Its ID.
    pub id: PluginId,
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Who made it.
    pub author: String,
    /// What it looks like, in a sentence.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Its licence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// Meant for people who need more contrast.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub high_contrast: bool,
    /// `light`, `dark` or both.
    pub appearances: Vec<String>,
    /// Swatches for the store's cards: panel, text, accent and selection per appearance.
    pub swatches: Vec<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Document {
    #[serde(rename = "$schema")]
    _schema: Option<String>,
    format: u32,
    id: String,
    name: String,
    version: String,
    author: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    license: Option<String>,
    #[serde(default)]
    homepage: Option<String>,
    #[serde(default)]
    high_contrast: Option<bool>,
    colors: Colors,
    #[serde(default)]
    radius: Option<Radius>,
    #[serde(default)]
    font: Option<Font>,
    #[serde(default)]
    vibrancy: Option<f64>,
    #[serde(default)]
    density: Option<Density>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Colors {
    light: Option<Palette>,
    dark: Option<Palette>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Palette {
    panel: String,
    surface: Option<String>,
    surface_raised: Option<String>,
    border: Option<String>,
    separator: Option<String>,
    hover: Option<String>,
    selection: Option<String>,
    text: String,
    text_secondary: String,
    text_tertiary: Option<String>,
    placeholder: Option<String>,
    accent: String,
    accent_contrast: Option<String>,
    success: Option<String>,
    warning: Option<String>,
    danger: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Radius {
    panel: Option<f64>,
    control: Option<f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Font {
    family: Option<String>,
    size: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Density {
    Comfortable,
    Compact,
}

/// Checks the text of a theme file: everything wrong with it, one problem per line, as
/// `path: message`.
///
/// # Errors
///
/// The problems, when there is one or more.
pub fn check_theme(text: &str) -> Result<ThemeInfo, Vec<String>> {
    let deserializer = &mut serde_json::Deserializer::from_str(text);
    let document: Document = serde_path_to_error::deserialize(deserializer).map_err(|error| {
        let path = error.path().to_string();
        let inner = error.into_inner();
        vec![if path == "." {
            inner.to_string()
        } else {
            format!("{path}: {inner}")
        }]
    })?;
    let mut problems = Vec::new();
    let mut add = |path: &str, message: &str| problems.push(format!("{path}: {message}"));

    let id = PluginId::parse(&document.id);
    check_fields(&document, &mut add);

    let high_contrast = document.high_contrast.unwrap_or(false);
    let mut appearances = Vec::new();
    let mut swatches = Vec::new();
    for (name, palette) in [
        ("light", &document.colors.light),
        ("dark", &document.colors.dark),
    ] {
        let Some(palette) = palette else { continue };
        appearances.push(name.to_owned());
        let at = format!("colors.{name}");
        match resolve(palette, name == "dark") {
            Err(role) => add(
                &format!("{at}.{role}"),
                "must be a color: #rrggbb, #rrggbbaa or rgb(r g b / a)",
            ),
            Ok(resolved) => {
                for problem in contrast_errors(&resolved, name == "dark", high_contrast) {
                    add(&format!("{at}.{}", problem.0), &problem.1);
                }
                swatches.push(vec![
                    palette.panel.clone(),
                    palette.text.clone(),
                    palette.accent.clone(),
                    palette
                        .selection
                        .clone()
                        .unwrap_or_else(|| resolved.selection.css()),
                ]);
            }
        }
    }
    if appearances.is_empty() {
        add("colors", "must set a light or a dark palette, or both");
    }

    match id {
        Ok(id) if problems.is_empty() => Ok(ThemeInfo {
            id,
            name: document.name,
            version: document.version,
            author: document.author,
            description: document.description.unwrap_or_default(),
            license: document.license,
            high_contrast,
            appearances,
            swatches,
        }),
        _ => Err(problems),
    }
}

/// Problems with everything but the colors.
fn check_fields(document: &Document, add: &mut impl FnMut(&str, &str)) {
    if document.format != THEME_FORMAT {
        add("format", &format!("must be {THEME_FORMAT}"));
    }
    if PluginId::parse(&document.id).is_err() {
        add(
            "id",
            "must be reverse-DNS like acme.midnight: lowercase words joined by dots",
        );
    }
    if Version::parse(&document.version).is_err() {
        add("version", "must be a version like 1.0.0");
    }
    let text_field =
        |value: &str, max: usize| !value.trim().is_empty() && value.chars().count() <= max;
    if !text_field(&document.name, 40) {
        add("name", "must be text of at most 40 characters");
    }
    if !text_field(&document.author, 80) {
        add("author", "must be text of at most 80 characters");
    }
    if let Some(description) = &document.description
        && description.chars().count() > 240
    {
        add("description", "must be at most 240 characters");
    }
    if let Some(license) = &document.license
        && !text_field(license, 80)
    {
        add("license", "must be text of at most 80 characters");
    }
    if let Some(homepage) = &document.homepage
        && !homepage.starts_with("https://")
    {
        add("homepage", "must be an https:// URL");
    }
    if let Some(radius) = &document.radius {
        bounded(add, "radius.panel", radius.panel, 0.0, 24.0);
        bounded(add, "radius.control", radius.control, 0.0, 16.0);
    }
    if let Some(font) = &document.font {
        bounded(add, "font.size", font.size, 12.0, 16.0);
        if let Some(family) = &font.family
            && (family.trim().is_empty()
                || family.chars().count() > 120
                || !family.chars().all(|c| {
                    c.is_ascii_alphanumeric() || matches!(c, ' ' | ',' | '\'' | '"' | '-')
                }))
        {
            add(
                "font.family",
                "must be font names separated by commas (letters, digits, spaces, quotes and \
                 hyphens; at most 120 characters)",
            );
        }
    }
    bounded(add, "vibrancy", document.vibrancy, 0.0, 1.0);
    let _ = &document.density;
}

fn bounded(add: &mut impl FnMut(&str, &str), path: &str, value: Option<f64>, min: f64, max: f64) {
    if let Some(value) = value
        && !(value.is_finite() && (min..=max).contains(&value))
    {
        add(path, &format!("must be a number from {min} to {max}"));
    }
}

/// A color with straight alpha: channels 0–255, alpha 0–1.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Rgba {
    r: f64,
    g: f64,
    b: f64,
    a: f64,
}

const WHITE: Rgba = Rgba {
    r: 255.0,
    g: 255.0,
    b: 255.0,
    a: 1.0,
};
const BLACK: Rgba = Rgba {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 1.0,
};

impl Rgba {
    fn with_alpha(self, a: f64) -> Self {
        Self { a, ..self }
    }

    /// `self` painted over `bottom`.
    fn over(self, bottom: Self) -> Self {
        let a = self.a + bottom.a * (1.0 - self.a);
        if a == 0.0 {
            return Self {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            };
        }
        let mix = |top: f64, under: f64| (top * self.a + under * bottom.a * (1.0 - self.a)) / a;
        Self {
            r: mix(self.r, bottom.r),
            g: mix(self.g, bottom.g),
            b: mix(self.b, bottom.b),
            a,
        }
    }

    fn mix(self, to: Self, amount: f64) -> Self {
        let step = |from: f64, to: f64| from + (to - from) * amount;
        Self {
            r: step(self.r, to.r),
            g: step(self.g, to.g),
            b: step(self.b, to.b),
            a: step(self.a, to.a),
        }
    }

    fn luminance(self) -> f64 {
        let linear = |value: f64| {
            let c = value / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }

    fn contrast(self, other: Self) -> f64 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    fn css(self) -> String {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "channels are rounded values from 0 to 255"
        )]
        let byte = |value: f64| value.round().clamp(0.0, 255.0) as u8;
        let mut text = format!("rgb({} {} {}", byte(self.r), byte(self.g), byte(self.b));
        if self.a < 1.0 {
            let _ = write!(text, " / {}", (self.a * 1000.0).round() / 1000.0);
        }
        text.push(')');
        text
    }
}

/// Parses a theme color: hex, or `rgb()`/`rgba()` in the comma or the space syntax.
fn parse_color(text: &str) -> Option<Rgba> {
    let text = text.trim();
    if let Some(digits) = text.strip_prefix('#') {
        if !matches!(digits.len(), 3 | 4 | 6 | 8) || !digits.chars().all(|c| c.is_ascii_hexdigit())
        {
            return None;
        }
        let expanded: String = if digits.len() <= 4 {
            digits.chars().flat_map(|c| [c, c]).collect()
        } else {
            digits.to_owned()
        };
        let byte = |index: usize| {
            u8::from_str_radix(&expanded[index..index + 2], 16)
                .ok()
                .map(f64::from)
        };
        return Some(Rgba {
            r: byte(0)?,
            g: byte(2)?,
            b: byte(4)?,
            a: if expanded.len() == 8 {
                byte(6)? / 255.0
            } else {
                1.0
            },
        });
    }
    let lower = text.to_ascii_lowercase();
    let body = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("rgb("))?
        .strip_suffix(')')?
        .trim();
    let (parts, alpha): (Vec<&str>, Option<&str>) = if body.contains(',') {
        let mut parts: Vec<&str> = body.split(',').map(str::trim).collect();
        let alpha = if parts.len() == 4 { parts.pop() } else { None };
        (parts, alpha)
    } else {
        let mut halves = body.split('/');
        let colors = halves.next()?;
        let alpha = halves.next().map(str::trim);
        if halves.next().is_some() {
            return None;
        }
        (colors.split_whitespace().collect(), alpha)
    };
    if parts.len() != 3 {
        return None;
    }
    let channel = |text: &str, alpha: bool| -> Option<f64> {
        let (number, percent) = match text.strip_suffix('%') {
            Some(number) => (number, true),
            None => (text, false),
        };
        if number.is_empty()
            || !number.chars().all(|c| c.is_ascii_digit() || c == '.')
            || number.matches('.').count() > 1
            || number == "."
        {
            return None;
        }
        let value: f64 = number.parse().ok()?;
        let value = match (alpha, percent) {
            (true, true) => value / 100.0,
            (false, true) => value / 100.0 * 255.0,
            (_, false) => value,
        };
        let max = if alpha { 1.0 } else { 255.0 };
        (0.0..=max).contains(&value).then_some(value)
    };
    Some(Rgba {
        r: channel(parts[0], false)?,
        g: channel(parts[1], false)?,
        b: channel(parts[2], false)?,
        a: match alpha {
            Some(alpha) => channel(alpha, true)?,
            None => 1.0,
        },
    })
}

/// Every role of a palette, filled in like the app does.
struct Resolved {
    panel: Rgba,
    surface_raised: Rgba,
    border: Rgba,
    selection: Rgba,
    text: Rgba,
    text_secondary: Rgba,
    text_tertiary: Rgba,
    placeholder: Rgba,
    accent: Rgba,
    accent_contrast: Rgba,
    success: Rgba,
    warning: Rgba,
    danger: Rgba,
}

/// The palette with its roles filled in, or the role whose color cannot be read.
fn resolve(palette: &Palette, dark: bool) -> Result<Resolved, &'static str> {
    let read = |role: &'static str, text: &str| parse_color(text).ok_or(role);
    let optional =
        |role: &'static str, text: &Option<String>| -> Result<Option<Rgba>, &'static str> {
            text.as_deref().map(|text| read(role, text)).transpose()
        };
    let panel = read("panel", &palette.panel)?;
    let text = read("text", &palette.text)?;
    let secondary = read("textSecondary", &palette.text_secondary)?;
    let accent = read("accent", &palette.accent)?;
    for (role, value) in [
        ("surface", &palette.surface),
        ("separator", &palette.separator),
        ("hover", &palette.hover),
    ] {
        optional(role, value)?;
    }
    let solid_panel = panel.over(if dark { BLACK } else { WHITE });
    let tint = |alpha: f64| text.with_alpha(alpha);
    let secondary_shown = secondary.over(solid_panel);
    let selection = optional("selection", &palette.selection)?
        .unwrap_or_else(|| tint(if dark { 0.1 } else { 0.075 }));
    let semantic = |light: Rgba, dark_color: Rgba| if dark { dark_color } else { light };
    let hex = |value: &str| parse_color(value).unwrap_or(BLACK);
    Ok(Resolved {
        panel,
        surface_raised: optional("surfaceRaised", &palette.surface_raised)?.unwrap_or_else(|| {
            solid_panel
                .mix(text.over(solid_panel), if dark { 0.08 } else { 0.02 })
                .with_alpha(0.98)
        }),
        border: optional("border", &palette.border)?.unwrap_or_else(|| tint(0.1)),
        selection,
        text,
        text_secondary: secondary,
        text_tertiary: optional("textTertiary", &palette.text_tertiary)?.unwrap_or_else(|| {
            fade_readable(
                secondary_shown,
                solid_panel,
                22,
                &[solid_panel, selection.over(solid_panel)],
            )
        }),
        placeholder: optional("placeholder", &palette.placeholder)?
            .unwrap_or_else(|| fade_readable(secondary_shown, solid_panel, 30, &[solid_panel])),
        accent,
        accent_contrast: optional("accentContrast", &palette.accent_contrast)?.unwrap_or_else(
            || {
                let ground = accent.over(solid_panel);
                if WHITE.contrast(ground) >= BLACK.contrast(ground) {
                    WHITE
                } else {
                    BLACK
                }
            },
        ),
        success: optional("success", &palette.success)?
            .unwrap_or_else(|| semantic(hex("#15803d"), hex("#4ade80"))),
        warning: optional("warning", &palette.warning)?
            .unwrap_or_else(|| semantic(hex("#b45309"), hex("#fbbf24"))),
        danger: optional("danger", &palette.danger)?
            .unwrap_or_else(|| semantic(hex("#dc2626"), hex("#f87171"))),
    })
}

/// `from` faded toward `to` by `percent`, or by less where that would bring it under 4.5:1 on
/// one of `grounds` (as `fadeReadable` in `@spellbar/ui`, in steps of 2 %).
fn fade_readable(from: Rgba, to: Rgba, percent: u32, grounds: &[Rgba]) -> Rgba {
    let mut step = percent / 2;
    while step > 0 {
        let color = from.mix(to, f64::from(step) / 50.0);
        if grounds.iter().all(|&ground| color.contrast(ground) >= 4.5) {
            return color;
        }
        step -= 1;
    }
    from
}

/// Where a role is painted.
#[derive(Clone, Copy)]
enum Ground {
    Panel,
    Raised,
    Selection,
    Accent,
}

/// The pairs whose contrast an error stops: role, where, the ratio needed, and the ratio
/// high-contrast themes need (the same list as `CONTRAST_CHECKS` in `@spellbar/ui`).
const CHECKS: &[(&str, Ground, Option<f64>, f64)] = &[
    ("text", Ground::Panel, Some(4.5), 7.0),
    ("text", Ground::Raised, Some(4.5), 7.0),
    ("text", Ground::Selection, Some(4.5), 7.0),
    ("textSecondary", Ground::Panel, Some(3.0), 7.0),
    ("textSecondary", Ground::Selection, Some(3.0), 7.0),
    ("textTertiary", Ground::Panel, None, 4.5),
    ("textTertiary", Ground::Selection, None, 4.5),
    ("placeholder", Ground::Panel, None, 4.5),
    ("accentContrast", Ground::Accent, Some(3.0), 7.0),
    ("accent", Ground::Panel, None, 4.5),
    ("success", Ground::Panel, None, 4.5),
    ("warning", Ground::Panel, None, 4.5),
    ("danger", Ground::Panel, None, 4.5),
    ("border", Ground::Panel, None, 3.0),
];

/// Pairs below what they need, as `(role, message)`.
fn contrast_errors(
    palette: &Resolved,
    dark: bool,
    high_contrast: bool,
) -> Vec<(&'static str, String)> {
    let panel = palette.panel.over(if dark { BLACK } else { WHITE });
    let mut errors = Vec::new();
    for &(role, ground, required, high) in CHECKS {
        let Some(needed) = (if high_contrast { Some(high) } else { required }) else {
            continue;
        };
        let background = match ground {
            Ground::Panel => panel,
            Ground::Raised => palette.surface_raised.over(panel),
            Ground::Selection => palette.selection.over(panel),
            Ground::Accent => palette.accent.over(panel),
        };
        let color = match role {
            "text" => palette.text,
            "textSecondary" => palette.text_secondary,
            "textTertiary" => palette.text_tertiary,
            "placeholder" => palette.placeholder,
            "accentContrast" => palette.accent_contrast,
            "accent" => palette.accent,
            "success" => palette.success,
            "warning" => palette.warning,
            "danger" => palette.danger,
            _ => palette.border,
        };
        let ratio = color.over(background).contrast(background);
        if ratio < needed - 0.005 {
            let ground = match ground {
                Ground::Panel => "the panel",
                Ground::Raised => "raised surfaces",
                Ground::Selection => "the selection",
                Ground::Accent => "the accent",
            };
            errors.push((
                role,
                format!(
                    "contrast on {ground} is {:.2}:1; needs {needed}:1",
                    (ratio * 100.0).floor() / 100.0
                ),
            ));
        }
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULT: &str = include_str!("../../../packages/ui/src/theme/builtin/default.json");
    const HIGH_CONTRAST: &str =
        include_str!("../../../packages/ui/src/theme/builtin/high-contrast.json");
    const EXTRAS: [&str; 4] = [
        include_str!("../../../themes/spellbar.paper/theme.json"),
        include_str!("../../../themes/spellbar.grove/theme.json"),
        include_str!("../../../themes/spellbar.ember/theme.json"),
        include_str!("../../../themes/spellbar.midnight/theme.json"),
    ];

    fn with(change: impl FnOnce(&mut serde_json::Value)) -> String {
        let mut value: serde_json::Value = serde_json::from_str(DEFAULT).expect("JSON");
        value["id"] = "acme.test".into();
        change(&mut value);
        value.to_string()
    }

    #[test]
    fn built_in_themes_pass() {
        for text in [DEFAULT, HIGH_CONTRAST].into_iter().chain(EXTRAS) {
            let info = check_theme(text).expect("valid");
            assert!(!info.appearances.is_empty());
            assert_eq!(info.swatches.len(), info.appearances.len());
        }
        let midnight = check_theme(EXTRAS[3]).expect("valid");
        assert_eq!(midnight.appearances, vec!["dark"]);
        assert_eq!(midnight.swatches[0][2], "#38bdf8");
        assert!(check_theme(HIGH_CONTRAST).expect("valid").high_contrast);
    }

    #[test]
    fn colors_read_like_the_app() {
        assert_eq!(
            parse_color("rgb(30 30 34 / 0.97)"),
            Some(Rgba {
                r: 30.0,
                g: 30.0,
                b: 34.0,
                a: 0.97
            })
        );
        assert_eq!(parse_color("rgba(10, 20, 30, 50%)").map(|c| c.a), Some(0.5));
        assert_eq!(parse_color("#ffffff80").map(|c| c.r), Some(255.0));
        for bad in [
            "red",
            "#12",
            "rgb(300 0 0)",
            "rgb(1 2)",
            "url(x)",
            "rgb(0 0 0 / 2)",
            "rgb(. 0 0)",
        ] {
            assert_eq!(parse_color(bad), None, "{bad}");
        }
        let gray = parse_color("#767676").expect("color");
        assert!((gray.contrast(WHITE) - 4.54).abs() < 0.01);
    }

    #[test]
    fn shape_problems_name_their_path() {
        let unknown = with(|value| value["glow"] = true.into());
        let problems = check_theme(&unknown).expect_err("unknown key");
        assert!(problems[0].contains("unknown field `glow`"), "{problems:?}");

        let role = with(|value| value["colors"]["dark"]["shine"] = "#fff".into());
        let problems = check_theme(&role).expect_err("unknown role");
        assert!(
            problems[0].starts_with("colors.dark.shine: unknown field `shine`"),
            "{problems:?}"
        );

        let bounds = with(|value| {
            value["format"] = 2.into();
            value["id"] = "Not An ID".into();
            value["version"] = "1".into();
            value["radius"]["panel"] = 99.into();
            value["font"]["family"] = "Inter; } body {".into();
            value["vibrancy"] = 2.into();
            value["colors"]["light"]["panel"] = "nope".into();
        });
        let problems = check_theme(&bounds).expect_err("out of bounds");
        let paths: Vec<&str> = problems
            .iter()
            .map(|problem| problem.split(':').next().unwrap_or_default())
            .collect();
        assert_eq!(
            paths,
            [
                "format",
                "id",
                "version",
                "radius.panel",
                "font.family",
                "vibrancy",
                "colors.light.panel"
            ]
        );
        let none = with(|value| value["colors"] = serde_json::json!({}));
        assert_eq!(
            check_theme(&none).expect_err("no palette"),
            ["colors: must set a light or a dark palette, or both"]
        );
    }

    #[test]
    fn unreadable_text_is_refused() {
        let weak = with(|value| value["colors"]["dark"]["text"] = "#555555".into());
        let problems = check_theme(&weak).expect_err("weak text");
        assert!(
            problems[0].starts_with("colors.dark.text: contrast on the panel is 2."),
            "{problems:?}"
        );
        assert!(problems[0].ends_with("needs 4.5:1"));
        // Weak hints only warn, in the editor: they install.
        let hints = with(|value| value["colors"]["dark"]["placeholder"] = "#3a3a3a".into());
        assert!(check_theme(&hints).is_ok());
    }

    #[test]
    fn high_contrast_themes_need_more() {
        let high = with(|value| value["highContrast"] = true.into());
        let problems = check_theme(&high).expect_err("default colors are not AAA");
        assert!(
            problems
                .iter()
                .any(|problem| problem.ends_with("needs 7:1")),
            "{problems:?}"
        );
    }
}
