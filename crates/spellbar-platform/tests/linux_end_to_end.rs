//! End-to-end discovery and watching on Linux against fixture desktop files in a temporary
//! XDG data directory. Everything runs in one test because it changes the process
//! environment.
#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use spellbar_platform::apps::{self, AppKind, AppWatcher, IconRef};

fn write(path: &Path, contents: &str) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(path, contents).expect("write");
}

fn desktop(name: &str, extra: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName={name}\nExec=/bin/true {}\n{extra}",
        name.to_lowercase()
    )
}

/// Creates fixture desktop files and an icon theme; returns `(home, data home, data dir)`.
fn create_fixtures(root: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let home = root.join("home");
    let data_home = home.join(".local/share");
    let system = root.join("usr/share");
    std::fs::create_dir_all(data_home.join("applications")).expect("mkdir");

    write(
        &system.join("applications/org.example.Editor.desktop"),
        &desktop(
            "Editor",
            "Name[de]=Bearbeiter\nKeywords=text;code;\nIcon=org.example.Editor\n",
        ),
    );
    write(
        &system.join("applications/hidden.desktop"),
        &desktop("Hidden", "NoDisplay=true\n"),
    );
    write(
        &system.join("applications/kde-only.desktop"),
        &desktop("KdeOnly", "OnlyShowIn=KDE;\n"),
    );
    write(
        &system.join("applications/masked.desktop"),
        &desktop("Masked", ""),
    );
    write(
        &data_home.join("applications/masked.desktop"),
        &desktop("Masked", "Hidden=true\n"),
    );
    write(
        &system.join("applications/vendor/tool.desktop"),
        &desktop("Tool", ""),
    );
    write(
        &system.join("icons/hicolor/index.theme"),
        "[Icon Theme]\nName=Hicolor\nDirectories=scalable/apps\n[scalable/apps]\nSize=48\nMinSize=1\nMaxSize=512\nType=Scalable\n",
    );
    write(
        &system.join("icons/hicolor/scalable/apps/org.example.Editor.svg"),
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16"/></svg>"#,
    );

    (home, data_home, system)
}

/// Adds a desktop file and waits for the watcher to report it.
fn check_watcher(data_home: &Path) {
    let (sender, receiver) = mpsc::channel();
    let watcher = AppWatcher::new(move |result| {
        let _ = sender.send(result);
    })
    .expect("watcher");
    assert!(
        watcher.dirs().contains(&data_home.join("applications")),
        "{:?}",
        watcher.dirs()
    );

    let started = Instant::now();
    write(
        &data_home.join("applications/new-app.desktop"),
        &desktop("New App", ""),
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let entries = receiver
            .recv_timeout(remaining)
            .expect("watcher callback")
            .expect("rescan");
        if entries.iter().any(|e| e.id.as_str() == "new-app.desktop") {
            break;
        }
    }
    assert!(
        started.elapsed() >= apps::watcher::DEBOUNCE / 2,
        "callback must be debounced"
    );
    drop(watcher);
}

#[test]
fn discovers_and_watches_fixture_entries() {
    let root = tempfile::tempdir().expect("tempdir");
    let (home, data_home, system) = create_fixtures(root.path());

    // SAFETY: this test binary has a single test, so no other thread reads the environment.
    unsafe {
        std::env::set_var("HOME", &home);
        std::env::set_var("XDG_DATA_HOME", &data_home);
        std::env::set_var("XDG_DATA_DIRS", &system);
        std::env::set_var("XDG_CONFIG_HOME", home.join(".config"));
        std::env::set_var("XDG_CURRENT_DESKTOP", "GNOME");
        std::env::set_var("LANG", "de_DE.UTF-8");
        std::env::remove_var("LC_ALL");
        std::env::remove_var("LC_MESSAGES");
    }

    let entries = apps::discover().expect("discover");
    let ids: Vec<&str> = entries.iter().map(|e| e.id.as_str()).collect();
    assert!(ids.contains(&"org.example.Editor.desktop"), "{ids:?}");
    assert!(ids.contains(&"vendor-tool.desktop"), "{ids:?}");
    for hidden in ["hidden.desktop", "kde-only.desktop", "masked.desktop"] {
        assert!(!ids.contains(&hidden), "{hidden} must be filtered: {ids:?}");
    }
    let editor = entries
        .iter()
        .find(|e| e.id.as_str() == "org.example.Editor.desktop")
        .expect("editor");
    assert_eq!(editor.name, "Bearbeiter");
    assert_eq!(editor.kind, AppKind::DesktopEntry);
    assert!(
        editor.keywords.iter().any(|k| k == "Editor"),
        "{:?}",
        editor.keywords
    );
    assert!(
        editor.keywords.iter().any(|k| k == "code"),
        "{:?}",
        editor.keywords
    );
    assert_eq!(editor.icon, IconRef::Themed("org.example.Editor".into()));
    let png = apps::load_icon(&editor.icon, 48)
        .expect("icon")
        .expect("icon found");
    assert!(png.starts_with(b"\x89PNG"));

    let app_dirs = apps::app_dirs();
    assert_eq!(app_dirs[0], data_home.join("applications"));
    assert_eq!(app_dirs[1], system.join("applications"));

    check_watcher(&data_home);
}
