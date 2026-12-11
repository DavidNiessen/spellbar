//! Opening settings pages on Linux desktops: finds the program that opens each page and
//! checks that the panel or module it needs is installed.

use std::path::{Path, PathBuf};

use super::{SettingsPage, SettingsPageInfo, SettingsPlatform, Target, info};
use crate::apps::linux::{ScanEnv, find_executable};
use crate::process::{Detached, spawn_detached};
use crate::{Error, Result};

pub(super) fn available(platform: SettingsPlatform) -> Vec<SettingsPageInfo> {
    let env = Env::from_process();
    platform
        .catalogs()
        .iter()
        .flat_map(|catalog| catalog.pages.iter().map(move |page| (catalog.app, page)))
        .filter(|(_, page)| env.command(page).is_some())
        .map(|(app, page)| info(page, app))
        .collect()
}

pub(super) fn open(page: &SettingsPage) -> Result<()> {
    let argv = Env::from_process()
        .command(page)
        .ok_or_else(|| Error::unsupported(format!("the {} settings page here", page.title)))?;
    spawn_detached(
        &Detached {
            argv: &argv,
            ..Detached::default()
        },
        page.title,
    )
}

/// What decides whether and how a page opens, injectable for tests.
#[derive(Debug, Clone, Default)]
struct Env {
    /// The directories of `$PATH`.
    path: Vec<PathBuf>,
    /// XDG data directories, which hold `applications/gnome-*-panel.desktop` and
    /// `cinnamon/cinnamon-settings/modules`.
    data_dirs: Vec<PathBuf>,
    /// Folders that hold Plasma 6 KCM plugins (`kcm_*.so`) and exist.
    kcm_dirs: Vec<PathBuf>,
    /// The Plasma major version, from `KDE_SESSION_VERSION`.
    plasma: u32,
}

impl Env {
    fn from_process() -> Self {
        let scan = ScanEnv::from_process();
        let plasma = plasma_version(std::env::var("KDE_SESSION_VERSION").ok().as_deref());
        let qt_plugin_path = std::env::var_os("QT_PLUGIN_PATH").unwrap_or_default();
        Self {
            path: scan.path,
            data_dirs: scan.data_dirs,
            kcm_dirs: kcm_dirs(&qt_plugin_dirs(&qt_plugin_path)),
            plasma,
        }
    }

    fn find(&self, program: &str) -> Option<String> {
        find_executable(program, &self.path).map(|path| path.to_string_lossy().into_owned())
    }

    /// The command line that opens the page, or `None` when it cannot be opened here.
    fn command(&self, page: &SettingsPage) -> Option<Vec<String>> {
        match page.target {
            Target::Gnome { args, fallback } => {
                let launcher = self.find("gnome-control-center")?;
                let args = self.gnome_args(args, fallback)?;
                Some(argv(launcher, args))
            }
            Target::Kde { module, plasma5 } => {
                let (launcher, module) = if self.plasma >= 6 {
                    if !self.has_kcm(module) {
                        return None;
                    }
                    (self.find("systemsettings")?, module)
                } else {
                    let launcher = self
                        .find("systemsettings5")
                        .or_else(|| self.find("systemsettings"))?;
                    (launcher, plasma5?)
                };
                Some(argv(launcher, &[module]))
            }
            Target::Cinnamon(module) => {
                let launcher = self.find("cinnamon-settings")?;
                self.has_cinnamon_module(module)
                    .then(|| argv(launcher, &[module]))
            }
            Target::Program { program, args } => Some(argv(self.find(program)?, args)),
            Target::MacPane { .. } | Target::MsSettings(_) | Target::WindowsTool { .. } => None,
        }
    }

    /// The first of `args` and `fallback` whose panel is installed. When no panel files are
    /// found at all, GNOME Settings is installed in an unusual way; then `args` is used.
    fn gnome_args(
        &self,
        args: &'static [&'static str],
        fallback: Option<&'static [&'static str]>,
    ) -> Option<&'static [&'static str]> {
        let panel = |args: &[&str]| {
            args.first().is_some_and(|panel| {
                self.has_data_file(&format!("applications/gnome-{panel}-panel.desktop"))
            })
        };
        // The Displays panel exists in every GNOME version, so its absence means that the
        // panels are not installed as desktop files here.
        if !panel(&["display"]) {
            return Some(args);
        }
        [Some(args), fallback]
            .into_iter()
            .flatten()
            .find(|args| panel(args))
    }

    fn has_kcm(&self, module: &str) -> bool {
        self.kcm_dirs.is_empty()
            || self
                .kcm_dirs
                .iter()
                .any(|dir| dir.join(format!("{module}.so")).is_file())
    }

    fn has_cinnamon_module(&self, module: &str) -> bool {
        let modules: Vec<PathBuf> = self
            .data_dirs
            .iter()
            .map(|dir| dir.join("cinnamon/cinnamon-settings/modules"))
            .filter(|dir| dir.is_dir())
            .collect();
        modules.is_empty()
            || modules
                .iter()
                .any(|dir| dir.join(format!("cs_{module}.py")).is_file())
    }

    fn has_data_file(&self, relative: &str) -> bool {
        self.data_dirs
            .iter()
            .any(|dir| dir.join(relative).is_file())
    }
}

fn argv(launcher: String, args: &[&str]) -> Vec<String> {
    std::iter::once(launcher)
        .chain(args.iter().map(|&arg| arg.to_owned()))
        .collect()
}

/// The Plasma major version from `KDE_SESSION_VERSION`; 6 when it is not set.
fn plasma_version(value: Option<&str>) -> u32 {
    value.and_then(|v| v.trim().parse().ok()).unwrap_or(6)
}

/// The Qt 6 plugin folders: those in `$QT_PLUGIN_PATH`, then the ones distributions use.
fn qt_plugin_dirs(qt_plugin_path: &std::ffi::OsStr) -> Vec<PathBuf> {
    let mut plugin_dirs: Vec<PathBuf> = std::env::split_paths(qt_plugin_path)
        .filter(|dir| dir.is_absolute())
        .collect();
    for lib in [
        "/usr/lib",
        "/usr/lib64",
        "/usr/local/lib",
        "/usr/local/lib64",
    ] {
        plugin_dirs.push(Path::new(lib).join("qt6/plugins"));
        // Debian and Ubuntu: /usr/lib/x86_64-linux-gnu/qt6/plugins.
        if let Ok(entries) = std::fs::read_dir(lib) {
            for entry in entries.flatten() {
                if entry.file_name().to_string_lossy().contains("-linux-") {
                    plugin_dirs.push(entry.path().join("qt6/plugins"));
                }
            }
        }
    }
    plugin_dirs
}

/// The folders under `plugin_dirs` where Plasma 6 installs System Settings modules. Only
/// folders that exist are returned.
fn kcm_dirs(plugin_dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut kcm_dirs = Vec::new();
    for dir in plugin_dirs {
        for sub in [
            "plasma/kcms/systemsettings",
            "plasma/kcms/systemsettings_qwidgets",
            "plasma/kcms",
        ] {
            let dir = dir.join(sub);
            if dir.is_dir() && !kcm_dirs.contains(&dir) {
                kcm_dirs.push(dir);
            }
        }
    }
    kcm_dirs
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    struct Fixture {
        root: tempfile::TempDir,
        env: Env,
    }

    impl Fixture {
        fn new() -> Self {
            let root = tempfile::tempdir().expect("tempdir");
            let env = Env {
                path: vec![root.path().join("bin")],
                data_dirs: vec![root.path().join("share")],
                kcm_dirs: Vec::new(),
                plasma: 6,
            };
            std::fs::create_dir_all(root.path().join("bin")).expect("bin");
            Self { root, env }
        }

        fn program(&self, name: &str) -> String {
            let path = self.root.path().join("bin").join(name);
            std::fs::write(&path, "#!/bin/sh\n").expect("write");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
            path.to_string_lossy().into_owned()
        }

        fn file(&self, relative: &str) {
            let path = self.root.path().join(relative);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
            std::fs::write(path, "").expect("write");
        }

        fn command(&self, platform: SettingsPlatform, id: &str) -> Option<Vec<String>> {
            let (_, page) = platform.page(id).expect(id);
            self.env.command(page)
        }
    }

    #[test]
    fn nothing_opens_without_the_settings_program() {
        let fixture = Fixture::new();
        for platform in [
            SettingsPlatform::Gnome,
            SettingsPlatform::Kde,
            SettingsPlatform::Cinnamon,
            SettingsPlatform::Xfce,
        ] {
            for catalog in platform.catalogs() {
                for page in catalog.pages {
                    assert_eq!(fixture.env.command(page), None, "{platform} {}", page.id);
                }
            }
        }
    }

    #[test]
    fn gnome_uses_the_panels_that_are_installed() {
        let fixture = Fixture::new();
        let launcher = fixture.program("gnome-control-center");
        // Without panel files every page opens with its current arguments.
        assert_eq!(
            fixture.command(SettingsPlatform::Gnome, "date-time"),
            Some(vec![launcher.clone(), "system".into(), "datetime".into()])
        );

        // GNOME 45: separate Date & Time panel, no System panel, no Wellbeing.
        for panel in [
            "display",
            "wifi",
            "datetime",
            "applications",
            "default-apps",
        ] {
            fixture.file(&format!("share/applications/gnome-{panel}-panel.desktop"));
        }
        assert_eq!(
            fixture.command(SettingsPlatform::Gnome, "date-time"),
            Some(vec![launcher.clone(), "datetime".into()])
        );
        assert_eq!(
            fixture.command(SettingsPlatform::Gnome, "wifi"),
            Some(vec![launcher.clone(), "wifi".into()])
        );
        assert_eq!(
            fixture.command(SettingsPlatform::Gnome, "default-apps"),
            Some(vec![launcher.clone(), "default-apps".into()])
        );
        assert_eq!(fixture.command(SettingsPlatform::Gnome, "wellbeing"), None);
        assert_eq!(fixture.command(SettingsPlatform::Gnome, "system"), None);

        // GNOME 46 and later: the System hub panel wins, Default Apps moved into Apps.
        fixture.file("share/applications/gnome-system-panel.desktop");
        std::fs::remove_file(
            fixture
                .root
                .path()
                .join("share/applications/gnome-default-apps-panel.desktop"),
        )
        .expect("remove");
        assert_eq!(
            fixture.command(SettingsPlatform::Gnome, "date-time"),
            Some(vec![launcher.clone(), "system".into(), "datetime".into()])
        );
        assert_eq!(
            fixture.command(SettingsPlatform::Gnome, "default-apps"),
            Some(vec![launcher, "applications".into()])
        );
    }

    #[test]
    fn plasma_uses_the_installed_modules_and_its_version() {
        let mut fixture = Fixture::new();
        let launcher = fixture.program("systemsettings");
        assert_eq!(
            fixture.command(SettingsPlatform::Kde, "night-light"),
            Some(vec![launcher.clone(), "kcm_nightlight".into()])
        );

        fixture.file("qt6/plasma/kcms/systemsettings/kcm_kscreen.so");
        fixture.env.kcm_dirs = kcm_dirs(&[fixture.root.path().join("qt6")]);
        assert_eq!(fixture.env.kcm_dirs.len(), 2, "{:?}", fixture.env.kcm_dirs);
        assert_eq!(
            fixture.command(SettingsPlatform::Kde, "display"),
            Some(vec![launcher.clone(), "kcm_kscreen".into()])
        );
        assert_eq!(fixture.command(SettingsPlatform::Kde, "firewall"), None);

        fixture.env.plasma = 5;
        fixture.env.kcm_dirs.clear();
        assert_eq!(
            fixture.command(SettingsPlatform::Kde, "night-light"),
            Some(vec![launcher.clone(), "kcm_nightcolor".into()])
        );
        assert_eq!(fixture.command(SettingsPlatform::Kde, "wallpaper"), None);
        let plasma5 = fixture.program("systemsettings5");
        assert_eq!(
            fixture.command(SettingsPlatform::Kde, "display"),
            Some(vec![plasma5, "kcm_kscreen".into()])
        );
    }

    #[test]
    fn cinnamon_checks_its_modules() {
        let fixture = Fixture::new();
        let launcher = fixture.program("cinnamon-settings");
        assert_eq!(
            fixture.command(SettingsPlatform::Cinnamon, "night-light"),
            Some(vec![launcher.clone(), "nightlight".into()])
        );
        fixture.file("share/cinnamon/cinnamon-settings/modules/cs_display.py");
        assert_eq!(
            fixture.command(SettingsPlatform::Cinnamon, "night-light"),
            None
        );
        assert_eq!(
            fixture.command(SettingsPlatform::Cinnamon, "display"),
            Some(vec![launcher, "display".into()])
        );
    }

    #[test]
    fn xfce_dialogs_and_tools_open_when_installed() {
        let fixture = Fixture::new();
        let panel = fixture.program("xfce4-panel");
        let editor = fixture.program("nm-connection-editor");
        assert_eq!(
            fixture.command(SettingsPlatform::Xfce, "panel"),
            Some(vec![panel, "--preferences".into()])
        );
        assert_eq!(
            fixture.command(SettingsPlatform::Xfce, "network"),
            Some(vec![editor])
        );
        assert_eq!(fixture.command(SettingsPlatform::Xfce, "display"), None);
    }

    #[test]
    fn reads_the_plasma_version() {
        assert_eq!(plasma_version(None), 6);
        assert_eq!(plasma_version(Some("5")), 5);
        assert_eq!(plasma_version(Some(" 6 ")), 6);
        assert_eq!(plasma_version(Some("")), 6);
    }
}
