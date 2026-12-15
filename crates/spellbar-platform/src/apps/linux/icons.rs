//! Freedesktop icon theme lookup (Icon Theme Specification 0.13) and SVG rendering.
//!
//! The current theme is read once from the desktop's settings (KDE `kdeglobals`, GTK
//! `settings.ini`, then GNOME's `gsettings`). Lookup walks the theme, its `Inherits` chain and
//! finally `hicolor`, preferring a directory that matches the requested size and otherwise the
//! closest one, then falls back to `/usr/share/pixmaps`. Parsed `index.theme` files are cached.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use resvg::{tiny_skia, usvg};

use super::ScanEnv;
use crate::apps::{IconRef, icon};
use crate::{Error, Result};

const EXTENSIONS: &[&str] = &["png", "svg", "xpm"];
const FALLBACK_THEME: &str = "hicolor";

pub(crate) fn load_icon(icon: &IconRef, size: u32) -> Result<Option<Vec<u8>>> {
    match icon {
        IconRef::Themed(name) => match lookup().find(name, size) {
            Some(path) => icon::load_file(&path, size),
            None => Ok(None),
        },
        IconRef::File(path) => icon::load_file(path, size),
        IconRef::System(_) | IconRef::None => Ok(None),
    }
}

/// The system's fonts, loaded on first use. Icons that draw letters with `<text>` (common for
/// terminal and editor icons) render empty without them.
fn system_fonts() -> Arc<usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut fonts = usvg::fontdb::Database::new();
            fonts.load_system_fonts();
            set_generic_families(&mut fonts);
            log::debug!("loaded {} font faces for SVG icons", fonts.len());
            Arc::new(fonts)
        })
        .clone()
}

/// Points the generic families (`sans-serif`, `serif`, `monospace`) at fonts this system has.
///
/// The font database defaults them to Arial, Times New Roman and Courier New, which most Linux
/// systems do not install, so `<text font-family="sans-serif">` would draw nothing. Fontconfig
/// knows the user's choice; without it, the first installed family from a list of common ones
/// is used.
fn set_generic_families(fonts: &mut usvg::fontdb::Database) {
    let installed: HashSet<String> = fonts
        .faces()
        .flat_map(|face| face.families.iter().map(|(name, _)| name.clone()))
        .collect();
    for (generic, common) in GENERIC_FAMILIES {
        let family = fontconfig_family(generic)
            .filter(|name| installed.contains(name))
            .or_else(|| {
                common
                    .iter()
                    .find(|name| installed.contains(**name))
                    .map(|name| (*name).to_owned())
            });
        let Some(family) = family else { continue };
        match *generic {
            "serif" => fonts.set_serif_family(family),
            "monospace" => fonts.set_monospace_family(family),
            _ => fonts.set_sans_serif_family(family),
        }
    }
}

/// Generic families and common Linux fonts for each, best first.
const GENERIC_FAMILIES: &[(&str, &[&str])] = &[
    (
        "sans-serif",
        &[
            "DejaVu Sans",
            "Noto Sans",
            "Liberation Sans",
            "Cantarell",
            "FreeSans",
        ],
    ),
    (
        "serif",
        &[
            "DejaVu Serif",
            "Noto Serif",
            "Liberation Serif",
            "FreeSerif",
        ],
    ),
    (
        "monospace",
        &[
            "DejaVu Sans Mono",
            "Noto Sans Mono",
            "Liberation Mono",
            "FreeMono",
        ],
    ),
];

/// The family fontconfig picks for `pattern`, if `fc-match` is installed.
fn fontconfig_family(pattern: &str) -> Option<String> {
    let output = Command::new("fc-match")
        .args(["--format=%{family[0]}", pattern])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let family = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success() && !family.is_empty()).then_some(family)
}

/// The font resolver shared by every render; it loads [`system_fonts`] the first time an
/// icon draws text.
fn font_resolver() -> &'static usvg::FontdbResolver {
    static RESOLVER: OnceLock<usvg::FontdbResolver> = OnceLock::new();
    RESOLVER.get_or_init(|| usvg::FontdbResolver::new(system_fonts))
}

/// Renders SVG data to a `size` × `size` PNG, centred and scaled to fit.
pub(crate) fn render_svg(data: &[u8], size: u32) -> Result<Vec<u8>> {
    let resolvers = usvg::Resolvers {
        font: font_resolver(),
        ..usvg::Resolvers::default()
    };
    let tree = usvg::Tree::from_data(data, &usvg::Options::default(), &resolvers)
        .map_err(|err| Error::Icon(format!("cannot parse SVG: {err}")))?;
    let mut pixmap = tiny_skia::Pixmap::new(size, size)
        .ok_or_else(|| Error::Icon(format!("cannot allocate a {size}px image")))?;
    let svg_size = tree.size();
    #[expect(clippy::cast_precision_loss, reason = "icon sizes are far below 2^24")]
    let target = size as f32;
    let scale = target / svg_size.width().max(svg_size.height());
    let dx = (target - svg_size.width() * scale) / 2.0;
    let dy = (target - svg_size.height() * scale) / 2.0;
    let transform = tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, dx, dy);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    pixmap
        .encode_png()
        .map_err(|err| Error::Icon(format!("cannot encode PNG: {err}")))
}

fn lookup() -> &'static IconLookup {
    static LOOKUP: OnceLock<IconLookup> = OnceLock::new();
    LOOKUP.get_or_init(|| {
        let theme = current_theme().unwrap_or_else(|| FALLBACK_THEME.to_owned());
        log::debug!("icon theme: {theme}");
        IconLookup::new(
            &ScanEnv::from_process().data_dirs,
            home_dir().as_deref(),
            theme,
        )
    })
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// Finds icon files in a theme and its parents.
#[derive(Debug)]
pub(crate) struct IconLookup {
    /// `~/.icons`, then `<data dir>/icons` for each data directory.
    base_dirs: Vec<PathBuf>,
    /// Fallback directories searched for `<name>.<ext>` directly.
    pixmap_dirs: Vec<PathBuf>,
    theme: String,
    themes: Mutex<HashMap<String, Option<Arc<Theme>>>>,
}

impl IconLookup {
    pub(crate) fn new(data_dirs: &[PathBuf], home: Option<&Path>, theme: String) -> Self {
        let base_dirs = home
            .map(|h| h.join(".icons"))
            .into_iter()
            .chain(data_dirs.iter().map(|d| d.join("icons")))
            .collect();
        Self {
            base_dirs,
            pixmap_dirs: vec![PathBuf::from("/usr/share/pixmaps")],
            theme,
            themes: Mutex::new(HashMap::new()),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_pixmap_dirs(mut self, dirs: Vec<PathBuf>) -> Self {
        self.pixmap_dirs = dirs;
        self
    }

    /// Finds the file for `name` closest to `size` pixels.
    pub(crate) fn find(&self, name: &str, size: u32) -> Option<PathBuf> {
        if name.is_empty() || name.contains('/') {
            return None;
        }
        for theme in self.chain() {
            if let Some(path) = theme.find(name, size) {
                return Some(path);
            }
        }
        self.pixmap_dirs.iter().find_map(|dir| {
            EXTENSIONS
                .iter()
                .map(|ext| dir.join(format!("{name}.{ext}")))
                .find(|p| p.is_file())
        })
    }

    /// The current theme, its ancestors depth first, then hicolor.
    fn chain(&self) -> Vec<Arc<Theme>> {
        let mut out: Vec<Arc<Theme>> = Vec::new();
        let mut stack = vec![self.theme.clone()];
        let mut visited: Vec<String> = Vec::new();
        while let Some(name) = stack.pop() {
            if visited.contains(&name) {
                continue;
            }
            visited.push(name.clone());
            if let Some(theme) = self.theme(&name) {
                // Push parents in reverse so the first parent is searched first.
                stack.extend(theme.inherits.iter().rev().cloned());
                out.push(theme);
            }
            if stack.is_empty() && !visited.iter().any(|v| v == FALLBACK_THEME) {
                stack.push(FALLBACK_THEME.to_owned());
            }
        }
        out
    }

    fn theme(&self, name: &str) -> Option<Arc<Theme>> {
        let mut themes = self.themes.lock().unwrap_or_else(PoisonError::into_inner);
        themes
            .entry(name.to_owned())
            .or_insert_with(|| Theme::load(name, &self.base_dirs).map(Arc::new))
            .clone()
    }
}

#[derive(Debug)]
struct Theme {
    /// The existing `<base>/<theme>` folders.
    roots: Vec<PathBuf>,
    dirs: Vec<ThemeDir>,
    inherits: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
struct ThemeDir {
    path: String,
    size: u32,
    scale: u32,
    kind: DirKind,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum DirKind {
    Fixed,
    Scalable { min: u32, max: u32 },
    Threshold(u32),
}

impl ThemeDir {
    fn matches(&self, size: u32) -> bool {
        if self.scale != 1 {
            return false;
        }
        match self.kind {
            DirKind::Fixed => self.size == size,
            DirKind::Scalable { min, max } => (min..=max).contains(&size),
            DirKind::Threshold(t) => {
                (self.size.saturating_sub(t)..=self.size.saturating_add(t)).contains(&size)
            }
        }
    }

    fn distance(&self, size: u32) -> u32 {
        let scale = self.scale.max(1);
        let (low, high) = match self.kind {
            DirKind::Fixed => (self.size, self.size),
            DirKind::Scalable { min, max } => (min, max),
            DirKind::Threshold(t) => (self.size.saturating_sub(t), self.size.saturating_add(t)),
        };
        let (low, high) = (low.saturating_mul(scale), high.saturating_mul(scale));
        if size < low {
            low - size
        } else {
            size.saturating_sub(high)
        }
    }
}

impl Theme {
    fn load(name: &str, base_dirs: &[PathBuf]) -> Option<Self> {
        let roots: Vec<PathBuf> = base_dirs
            .iter()
            .map(|b| b.join(name))
            .filter(|p| p.is_dir())
            .collect();
        let index = roots
            .iter()
            .find_map(|r| std::fs::read_to_string(r.join("index.theme")).ok())?;
        Some(Self::parse(&index, roots))
    }

    fn parse(index: &str, roots: Vec<PathBuf>) -> Self {
        let groups = parse_ini(index);
        let main = groups.get("Icon Theme");
        let list = |key: &str| -> Vec<String> {
            main.and_then(|g| g.get(key))
                .map(|v| {
                    v.split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default()
        };
        let mut names = list("Directories");
        names.extend(list("ScaledDirectories"));
        let mut dirs = Vec::new();
        for name in names {
            let Some(group) = groups.get(&name) else {
                continue;
            };
            let number = |key: &str| group.get(key).and_then(|v| v.trim().parse::<u32>().ok());
            let Some(size) = number("Size") else { continue };
            let kind = match group.get("Type").map(|t| t.trim()) {
                Some("Fixed") => DirKind::Fixed,
                Some("Scalable") => DirKind::Scalable {
                    min: number("MinSize").unwrap_or(size),
                    max: number("MaxSize").unwrap_or(size),
                },
                _ => DirKind::Threshold(number("Threshold").unwrap_or(2)),
            };
            let dir = ThemeDir {
                path: name,
                size,
                scale: number("Scale").unwrap_or(1),
                kind,
            };
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
        Self {
            roots,
            dirs,
            inherits: list("Inherits"),
        }
    }

    fn find(&self, name: &str, size: u32) -> Option<PathBuf> {
        let file_in = |dir: &ThemeDir| {
            self.roots.iter().find_map(|root| {
                EXTENSIONS
                    .iter()
                    .map(|ext| root.join(&dir.path).join(format!("{name}.{ext}")))
                    .find(|p| p.is_file())
            })
        };
        if let Some(path) = self
            .dirs
            .iter()
            .filter(|d| d.matches(size))
            .find_map(file_in)
        {
            return Some(path);
        }
        let mut best: Option<(u32, PathBuf)> = None;
        for dir in &self.dirs {
            let distance = dir.distance(size);
            if best.as_ref().is_some_and(|(d, _)| *d <= distance) {
                continue;
            }
            if let Some(path) = file_in(dir) {
                best = Some((distance, path));
            }
        }
        best.map(|(_, path)| path)
    }
}

/// Parses an INI-style file into groups of key/value pairs (first occurrence wins).
fn parse_ini(text: &str) -> HashMap<String, HashMap<String, String>> {
    let mut groups: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut current: Option<String> = None;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            current = Some(name.to_owned());
            continue;
        }
        if let (Some(group), Some((key, value))) = (&current, line.split_once('=')) {
            groups
                .entry(group.clone())
                .or_default()
                .entry(key.trim().to_owned())
                .or_insert_with(|| value.trim().to_owned());
        }
    }
    groups
}

/// Reads the user's icon theme from desktop settings.
fn current_theme() -> Option<String> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| home_dir().map(|h| h.join(".config")))?;
    let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let kde = desktops.split(':').any(|d| d.eq_ignore_ascii_case("KDE"));
    let from_file = |file: &str, group: &str, key: &str| {
        let text = std::fs::read_to_string(config.join(file)).ok()?;
        parse_ini(&text)
            .get(group)?
            .get(key)
            .filter(|v| !v.is_empty())
            .cloned()
    };
    if kde && let Some(theme) = from_file("kdeglobals", "Icons", "Theme") {
        return Some(theme);
    }
    if let Some(theme) = gsettings_theme() {
        return Some(theme);
    }
    from_file("gtk-4.0/settings.ini", "Settings", "gtk-icon-theme-name")
        .or_else(|| from_file("gtk-3.0/settings.ini", "Settings", "gtk-icon-theme-name"))
        .or_else(|| kde.then(|| "breeze".to_owned()))
}

fn gsettings_theme() -> Option<String> {
    let output = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "icon-theme"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8(output.stdout).ok()?;
    let value = value.trim().trim_matches('\'').trim();
    (!value.is_empty()).then(|| value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, contents: &str) {
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(path, contents).expect("write");
    }

    const THEME_INDEX: &str = "\
[Icon Theme]
Name=Test
Inherits=Parent
Directories=16x16/apps,48x48/apps,scalable/apps,32x32@2/apps
ScaledDirectories=32x32@2/apps

[16x16/apps]
Size=16
Type=Fixed

[48x48/apps]
Size=48
Type=Threshold

[scalable/apps]
Size=128
MinSize=8
MaxSize=512
Type=Scalable

[32x32@2/apps]
Size=32
Scale=2
Type=Fixed
";

    fn fixture() -> (tempfile::TempDir, IconLookup) {
        let dir = tempfile::tempdir().expect("tempdir");
        let data = dir.path().join("share");
        let icons = data.join("icons");
        write(&icons.join("Test/index.theme"), THEME_INDEX);
        write(&icons.join("Test/16x16/apps/small.png"), "");
        write(&icons.join("Test/48x48/apps/editor.png"), "");
        write(&icons.join("Test/scalable/apps/editor.svg"), "");
        write(&icons.join("Test/32x32@2/apps/hidpi.png"), "");
        write(
            &icons.join("Parent/index.theme"),
            "[Icon Theme]\nDirectories=apps\n[apps]\nSize=48\nType=Fixed\n",
        );
        write(&icons.join("Parent/apps/parent-only.png"), "");
        write(
            &icons.join("hicolor/index.theme"),
            "[Icon Theme]\nDirectories=48x48/apps\n[48x48/apps]\nSize=48\nType=Threshold\n",
        );
        write(&icons.join("hicolor/48x48/apps/fallback.png"), "");
        write(&dir.path().join("pixmaps/legacy.xpm"), "");
        let lookup = IconLookup::new(&[data], None, "Test".into())
            .with_pixmap_dirs(vec![dir.path().join("pixmaps")]);
        (dir, lookup)
    }

    fn found(lookup: &IconLookup, name: &str, size: u32) -> Option<String> {
        lookup
            .find(name, size)
            .map(|p| p.to_string_lossy().into_owned())
    }

    #[test]
    fn finds_icons_by_size_and_inheritance() {
        let (_dir, lookup) = fixture();
        let cases = [
            (
                "editor",
                48,
                Some("/share/icons/Test/48x48/apps/editor.png"),
            ),
            (
                "editor",
                50,
                Some("/share/icons/Test/48x48/apps/editor.png"),
            ),
            (
                "editor",
                256,
                Some("/share/icons/Test/scalable/apps/editor.svg"),
            ),
            (
                "editor",
                16,
                Some("/share/icons/Test/scalable/apps/editor.svg"),
            ),
            ("small", 16, Some("/share/icons/Test/16x16/apps/small.png")),
            ("small", 256, Some("/share/icons/Test/16x16/apps/small.png")),
            (
                "hidpi",
                64,
                Some("/share/icons/Test/32x32@2/apps/hidpi.png"),
            ),
            (
                "parent-only",
                32,
                Some("/share/icons/Parent/apps/parent-only.png"),
            ),
            (
                "fallback",
                32,
                Some("/share/icons/hicolor/48x48/apps/fallback.png"),
            ),
            ("legacy", 32, Some("/pixmaps/legacy.xpm")),
            ("missing", 32, None),
            ("../escape", 32, None),
        ];
        for (name, size, expected) in cases {
            let got = found(&lookup, name, size);
            let ok = match (&got, expected) {
                (Some(got), Some(expected)) => got.ends_with(expected),
                (None, None) => true,
                _ => false,
            };
            assert!(ok, "{name}@{size}: got {got:?}, expected {expected:?}");
        }
    }

    #[test]
    fn inheritance_cycles_terminate() {
        let dir = tempfile::tempdir().expect("tempdir");
        let icons = dir.path().join("icons");
        for (name, parent) in [("A", "B"), ("B", "A")] {
            write(
                &icons.join(name).join("index.theme"),
                &format!("[Icon Theme]\nInherits={parent}\nDirectories=\n"),
            );
        }
        let lookup = IconLookup::new(&[dir.path().to_path_buf()], None, "A".into())
            .with_pixmap_dirs(Vec::new());
        assert_eq!(lookup.find("anything", 32), None);
        assert_eq!(lookup.chain().len(), 2);
    }

    #[test]
    fn directory_matching() {
        let fixed = ThemeDir {
            path: String::new(),
            size: 32,
            scale: 1,
            kind: DirKind::Fixed,
        };
        assert!(fixed.matches(32));
        assert!(!fixed.matches(33));
        assert_eq!(fixed.distance(40), 8);
        let threshold = ThemeDir {
            kind: DirKind::Threshold(2),
            ..fixed.clone()
        };
        assert!(threshold.matches(34));
        assert!(!threshold.matches(35));
        assert_eq!(threshold.distance(29), 1);
        let scaled = ThemeDir { scale: 2, ..fixed };
        assert!(!scaled.matches(32));
        assert_eq!(scaled.distance(64), 0);
    }

    #[test]
    fn renders_svg_text_with_system_fonts() {
        if system_fonts().is_empty() {
            eprintln!("skipped: this machine has no fonts");
            return;
        }
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48"><text x="4" y="44" font-family="sans-serif" font-size="48" fill="#00f">T</text></svg>"##;
        let png = render_svg(svg, 48).expect("render");
        let image = image::load_from_memory(&png).expect("decode").to_rgba8();
        assert!(
            image.pixels().any(|pixel| pixel.0[3] > 0),
            "the text must be drawn"
        );
    }

    #[test]
    fn renders_compressed_svg() {
        use std::io::Write;
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8" fill="#f00"/></svg>"##;
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(svg).expect("compress");
        let svgz = encoder.finish().expect("compress");
        let png = render_svg(&svgz, 16).expect("render");
        assert_eq!(image::load_from_memory(&png).expect("decode").width(), 16);
    }

    #[test]
    fn renders_svg_to_requested_size() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="20"><rect width="10" height="20" fill="#f00"/></svg>"##;
        let png = render_svg(svg, 32).expect("render");
        let image = image::load_from_memory(&png).expect("decode").to_rgba8();
        assert_eq!(image.dimensions(), (32, 32));
        // Centred horizontally: transparent on the left edge, red in the middle.
        assert_eq!(image.get_pixel(0, 16).0[3], 0);
        assert_eq!(image.get_pixel(16, 16).0, [255, 0, 0, 255]);
        assert!(render_svg(b"not svg", 32).is_err());
    }

    #[test]
    fn load_icon_renders_themed_svg_and_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let svg = dir.path().join("icon.svg");
        std::fs::write(
            &svg,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><circle cx="4" cy="4" r="4"/></svg>"#,
        )
        .expect("write");
        let png = load_icon(&IconRef::File(svg), 24)
            .expect("load")
            .expect("some");
        let image = image::load_from_memory(&png).expect("decode");
        assert_eq!((image.width(), image.height()), (24, 24));
        assert_eq!(load_icon(&IconRef::None, 24).expect("load"), None);
    }
}
