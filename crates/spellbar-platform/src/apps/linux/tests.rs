use std::os::unix::fs::PermissionsExt;

use super::*;

fn write(path: &Path, contents: &str) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(path, contents).expect("write");
}

fn make_executable(path: &Path) {
    write(path, "#!/bin/sh\n");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
}

fn env_with(data_dirs: Vec<PathBuf>) -> ScanEnv {
    ScanEnv {
        data_dirs,
        desktops: vec!["GNOME".into()],
        locale: Locale::parse("de_DE.UTF-8"),
        path: Vec::new(),
        flatpak_dirs: Vec::new(),
        snap_dirs: Vec::new(),
    }
}

fn evaluate_text(text: &str, env: &ScanEnv) -> Option<AppEntry> {
    let entry = DesktopEntry::parse(text).expect("parse");
    evaluate(
        &entry,
        "test.desktop",
        Path::new("/a/test.desktop"),
        AppKind::DesktopEntry,
        env,
    )
    .map(|c| c.entry)
}

#[test]
fn scan_env_defaults_and_order() {
    let vars = |key: &str| match key {
        "HOME" => Some("/home/u".to_owned()),
        "XDG_DATA_DIRS" => Some("/usr/share/:/opt/share:relative:/usr/share".to_owned()),
        "XDG_CURRENT_DESKTOP" => Some("ubuntu:GNOME".to_owned()),
        "PATH" => Some("/usr/bin:/bin".to_owned()),
        "LANG" => Some("fr_FR.UTF-8".to_owned()),
        _ => None,
    };
    let env = ScanEnv::from_vars(vars);
    let dirs: Vec<_> = env
        .data_dirs
        .iter()
        .map(|d| d.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        dirs,
        [
            "/home/u/.local/share",
            "/usr/share",
            "/opt/share",
            "/home/u/.local/share/flatpak/exports/share",
            "/var/lib/flatpak/exports/share",
            "/var/lib/snapd/desktop",
        ]
    );
    assert_eq!(env.desktops, ["ubuntu", "GNOME"]);
    assert_eq!(env.path, [PathBuf::from("/usr/bin"), PathBuf::from("/bin")]);
    assert_eq!(env.locale, Locale::parse("fr_FR"));
    assert_eq!(
        env.kind_of_dir(Path::new("/var/lib/snapd/desktop")),
        AppKind::Snap
    );
    assert_eq!(
        env.kind_of_dir(Path::new("/var/lib/flatpak/exports/share")),
        AppKind::Flatpak
    );
    assert_eq!(
        env.kind_of_dir(Path::new("/usr/share")),
        AppKind::DesktopEntry
    );
}

#[test]
fn scan_env_without_variables() {
    let env = ScanEnv::from_vars(|key| (key == "HOME").then(|| "/root".to_owned()));
    assert_eq!(env.data_dirs[0], PathBuf::from("/root/.local/share"));
    assert_eq!(env.data_dirs[1], PathBuf::from("/usr/local/share"));
    assert_eq!(env.data_dirs[2], PathBuf::from("/usr/share"));
    assert!(env.desktops.is_empty());
    assert_eq!(env.locale, None);
}

#[test]
fn desktop_file_ids() {
    let root = Path::new("/usr/share/applications");
    assert_eq!(
        desktop_file_id(root, &root.join("org.gnome.Nautilus.desktop")).as_deref(),
        Some("org.gnome.Nautilus.desktop")
    );
    assert_eq!(
        desktop_file_id(root, &root.join("kde4/kate.desktop")).as_deref(),
        Some("kde4-kate.desktop")
    );
    assert_eq!(
        desktop_file_id(root, Path::new("/elsewhere/x.desktop")),
        None
    );
}

#[test]
fn filtering_rules() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = dir.path().join("bin");
    make_executable(&bin.join("present"));
    let mut env = env_with(Vec::new());
    env.path = vec![bin.clone()];
    let base = "[Desktop Entry]\nName=App\nExec=app %U\n";
    let cases: [(&str, bool); 20] = [
        ("Type=Application\n", true),
        ("", false),
        ("Type=Link\nURL=https://example.com\n", false),
        ("Type=Directory\n", false),
        ("Type=Application\nHidden=true\n", false),
        ("Type=Application\nHidden=false\n", true),
        ("Type=Application\nNoDisplay=true\n", false),
        ("Type=Application\nOnlyShowIn=KDE;\n", false),
        ("Type=Application\nOnlyShowIn=KDE;GNOME;\n", true),
        ("Type=Application\nOnlyShowIn=gnome;\n", true),
        ("Type=Application\nNotShowIn=GNOME;\n", false),
        ("Type=Application\nNotShowIn=KDE;\n", true),
        ("Type=Application\nTryExec=present\n", true),
        ("Type=Application\nTryExec=missing-program\n", false),
        (
            &format!(
                "Type=Application\nTryExec={}\n",
                bin.join("present").display()
            ),
            true,
        ),
        ("Type=Application\nTryExec=/nonexistent/program\n", false),
        ("Type=Application\nTryExec=\n", true),
        ("Type=Application\nExec=\"unterminated\n", true), // the first Exec wins
        ("Type=Application\nTerminal=true\n", true),
        ("Type=Application\nName=\n", true), // the first Name wins
    ];
    for (extra, visible) in cases {
        let text = format!("{base}{extra}");
        assert_eq!(evaluate_text(&text, &env).is_some(), visible, "{extra}");
    }

    let no_exec = "[Desktop Entry]\nType=Application\nName=App\n";
    assert!(evaluate_text(no_exec, &env).is_none());
    assert!(evaluate_text(&format!("{no_exec}DBusActivatable=true\n"), &env).is_some());
    assert!(evaluate_text("[Desktop Entry]\nType=Application\nName= \nExec=x\n", &env).is_none());
    assert!(
        evaluate_text(
            "[Desktop Entry]\nType=Application\nName=X\nExec=\"open\n",
            &env
        )
        .is_none()
    );

    env.desktops.clear();
    assert!(
        evaluate_text(
            &format!("{base}Type=Application\nOnlyShowIn=GNOME;\n"),
            &env
        )
        .is_none()
    );
    assert!(evaluate_text(&format!("{base}Type=Application\nNotShowIn=GNOME;\n"), &env).is_some());
}

#[test]
fn extracts_names_keywords_and_icons() {
    let env = env_with(Vec::new());
    let text = "[Desktop Entry]
Type=Application
Name=Files
Name[de]=Dateien
GenericName=File Manager
GenericName[de]=Dateiverwaltung
Comment=Access and organize files
Comment[de]=Auf Dateien zugreifen
Keywords=folder;manager;explore;
Keywords[de]=Ordner;Explorer;
Exec=env GDK_BACKEND=x11 /usr/bin/nautilus --new-window %U
Icon=org.gnome.Nautilus
";
    let app = evaluate_text(text, &env).expect("visible");
    assert_eq!(app.name, "Dateien");
    assert_eq!(
        app.keywords,
        [
            "Files",
            "Dateiverwaltung",
            "File Manager",
            "Ordner",
            "Explorer",
            "folder",
            "manager",
            "explore",
            "nautilus"
        ]
    );
    assert_eq!(app.description.as_deref(), Some("Auf Dateien zugreifen"));
    assert_eq!(app.icon, IconRef::Themed("org.gnome.Nautilus".into()));
    assert_eq!(app.kind, AppKind::DesktopEntry);
}

#[test]
fn detects_flatpak_and_snap_keys() {
    let env = env_with(Vec::new());
    let flatpak = "[Desktop Entry]\nType=Application\nName=Web\nExec=/usr/bin/flatpak run --command=web org.example.Web @@u %u @@\nX-Flatpak=org.example.Web\n";
    let app = evaluate_text(flatpak, &env).expect("visible");
    assert_eq!(app.kind, AppKind::Flatpak);
    assert!(
        app.keywords.is_empty(),
        "flatpak is not a useful keyword: {:?}",
        app.keywords
    );
    let snap = "[Desktop Entry]\nType=Application\nName=Chat Pro\nExec=env BAMF_DESKTOP_FILE_HINT=/var/lib/snapd/desktop/applications/chat_chat.desktop /snap/bin/chat %U\nX-SnapInstanceName=chat\n";
    let app = evaluate_text(snap, &env).expect("visible");
    assert_eq!(app.kind, AppKind::Snap);
    assert_eq!(app.keywords, ["chat"]);
}

#[test]
fn program_names() {
    let argv = |s: &str| exec::split(s).expect("split");
    let cases = [
        ("firefox %u", Some("firefox")),
        ("/opt/app/bin/App --flag", Some("App")),
        ("env A=1 B=2 /usr/bin/tool", Some("tool")),
        ("env -u X tool", Some("tool")),
        ("env A=1", None),
        ("sh -c 'exec foo'", None),
        ("flatpak run org.x.Y", None),
        ("python3 /usr/share/app/main.py", None),
    ];
    for (exec, expected) in cases {
        assert_eq!(program_name(&argv(exec)).as_deref(), expected, "{exec}");
    }
}

#[test]
fn icon_refs() {
    let cases = [
        (None, IconRef::None),
        (Some("  "), IconRef::None),
        (Some("firefox"), IconRef::Themed("firefox".into())),
        (Some("firefox.png"), IconRef::Themed("firefox".into())),
        (
            Some("org.gnome.Settings"),
            IconRef::Themed("org.gnome.Settings".into()),
        ),
        (
            Some("/opt/app/icon.svg"),
            IconRef::File("/opt/app/icon.svg".into()),
        ),
    ];
    for (icon, expected) in cases {
        assert_eq!(icon_ref(icon), expected, "{icon:?}");
    }
}

#[test]
fn scan_applies_precedence_and_masking() {
    let dir = tempfile::tempdir().expect("tempdir");
    let user = dir.path().join("user");
    let system = dir.path().join("system");
    let flatpak = dir.path().join("flatpak");
    let app = |name: &str, extra: &str| {
        format!(
            "[Desktop Entry]\nType=Application\nName={name}\nExec={}\n{extra}",
            name.to_lowercase()
        )
    };
    write(
        &user.join("applications/editor.desktop"),
        &app("UserEditor", ""),
    );
    write(
        &system.join("applications/editor.desktop"),
        &app("SystemEditor", ""),
    );
    write(
        &user.join("applications/masked.desktop"),
        &app("Masked", "Hidden=true\n"),
    );
    write(
        &system.join("applications/masked.desktop"),
        &app("Masked", ""),
    );
    write(
        &system.join("applications/kde/viewer.desktop"),
        &app("Viewer", ""),
    );
    write(
        &system.join("applications/broken.desktop"),
        "not a desktop file",
    );
    write(&system.join("applications/notes.txt"), &app("Ignored", ""));
    write(
        &flatpak.join("applications/org.example.Paint.desktop"),
        &app("Paint", ""),
    );
    let mut env = env_with(vec![
        user,
        system,
        flatpak.clone(),
        dir.path().join("missing"),
    ]);
    env.flatpak_dirs = vec![flatpak];
    env.locale = None;

    let found: Vec<(String, String, AppKind)> = scan(&env)
        .into_iter()
        .map(|c| (c.entry.id.to_string(), c.entry.name, c.entry.kind))
        .collect();
    assert_eq!(
        found,
        [
            (
                "editor.desktop".into(),
                "UserEditor".into(),
                AppKind::DesktopEntry
            ),
            (
                "kde-viewer.desktop".into(),
                "Viewer".into(),
                AppKind::DesktopEntry
            ),
            (
                "org.example.Paint.desktop".into(),
                "Paint".into(),
                AppKind::Flatpak
            ),
        ]
    );
}

#[test]
fn identical_exec_lines_share_a_target() {
    let env = env_with(Vec::new());
    let target = |text: &str| {
        let entry = DesktopEntry::parse(text).expect("parse");
        evaluate(
            &entry,
            "x.desktop",
            Path::new("/x.desktop"),
            AppKind::DesktopEntry,
            &env,
        )
        .expect("visible")
        .target
    };
    let a = target("[Desktop Entry]\nType=Application\nName=A\nExec=app --new %U\n");
    let b = target("[Desktop Entry]\nType=Application\nName=B\nExec=app  --new %F\n");
    let c = target("[Desktop Entry]\nType=Application\nName=C\nExec=app --other\n");
    assert_eq!(a, b);
    assert_ne!(a, c);
}

#[test]
fn terminal_commands() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = dir.path().join("bin");
    let path = vec![bin.clone()];
    let argv = vec!["htop".to_owned(), "-d".to_owned(), "10".to_owned()];
    assert_eq!(terminal_command(argv.clone(), None, &path), None);

    make_executable(&bin.join("xterm"));
    assert_eq!(
        terminal_command(argv.clone(), None, &path).expect("xterm"),
        ["xterm", "-e", "htop", "-d", "10"]
    );

    make_executable(&bin.join("gnome-terminal"));
    assert_eq!(
        terminal_command(argv.clone(), None, &path).expect("gnome"),
        ["gnome-terminal", "--", "htop", "-d", "10"]
    );

    make_executable(&bin.join("kitty"));
    assert_eq!(
        terminal_command(argv.clone(), Some("kitty"), &path).expect("kitty"),
        ["kitty", "htop", "-d", "10"]
    );

    make_executable(&bin.join("myterm"));
    assert_eq!(
        terminal_command(argv.clone(), Some("myterm"), &path).expect("custom"),
        ["myterm", "-e", "htop", "-d", "10"]
    );

    // An unusable $TERMINAL falls back to the known list.
    assert_eq!(
        terminal_command(argv, Some("missing-term"), &path).expect("fallback")[0],
        "gnome-terminal"
    );
}

#[test]
fn pkexec_commands() {
    let vars = |key: &str| match key {
        "DISPLAY" => Some(":0".to_owned()),
        "WAYLAND_DISPLAY" => Some(String::new()),
        _ => None,
    };
    let command = pkexec_command(
        vec!["gparted".into(), "/dev/sda".into()],
        &[("LANG".into(), "C".into())],
        vars,
    );
    assert_eq!(
        command,
        [
            "pkexec",
            "env",
            "DISPLAY=:0",
            "LANG=C",
            "gparted",
            "/dev/sda"
        ]
    );
}

#[test]
fn finds_executables() {
    let dir = tempfile::tempdir().expect("tempdir");
    make_executable(&dir.path().join("tool"));
    write(&dir.path().join("data"), "not executable");
    let path = vec![dir.path().to_path_buf()];
    assert_eq!(
        find_executable("tool", &path),
        Some(dir.path().join("tool"))
    );
    assert_eq!(find_executable("data", &path), None);
    assert_eq!(find_executable("missing", &path), None);
    let absolute = dir.path().join("tool").to_string_lossy().into_owned();
    assert_eq!(
        find_executable(&absolute, &[]),
        Some(dir.path().join("tool"))
    );
    assert_eq!(find_executable("./tool", &path), None);
}

#[test]
fn launch_expands_exec_and_passes_options() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = dir.path().join("out.txt");
    let desktop = dir.path().join("recorder.desktop");
    write(
        &desktop,
        &format!(
            "[Desktop Entry]\nType=Application\nName=Recorder\nIcon=rec\nPath=/\n\
             Exec=sh -c 'printf \"%%s|\" \"$@\" \"$REC_VAR\" \"$PWD\" > {}' sh %i %c %U\n",
            out.display()
        ),
    );
    let app = AppEntry {
        id: AppId::new("recorder.desktop"),
        name: "Recorder".into(),
        keywords: Vec::new(),
        path: desktop,
        kind: AppKind::DesktopEntry,
        description: None,
        icon: IconRef::None,
    };
    let options = LaunchOptions {
        args: vec!["a b".into(), "c".into()],
        env: vec![("REC_VAR".into(), "set".into())],
        working_dir: Some(dir.path().to_path_buf()),
        elevated: false,
    };
    launch(&app, &options).expect("launch");
    let expected = format!("--icon|rec|Recorder|a b|c|set|{}|", dir.path().display());
    for _ in 0..100 {
        if std::fs::read_to_string(&out).is_ok_and(|text| text == expected) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!(
        "unexpected output {:?}, wanted {expected:?}",
        std::fs::read_to_string(&out)
    );
}

#[test]
fn launch_reports_missing_exec() {
    let dir = tempfile::tempdir().expect("tempdir");
    let desktop = dir.path().join("x.desktop");
    write(&desktop, "[Desktop Entry]\nType=Application\nName=X\n");
    let app = AppEntry {
        id: AppId::new("x.desktop"),
        name: "X".into(),
        keywords: Vec::new(),
        path: desktop,
        kind: AppKind::DesktopEntry,
        description: None,
        icon: IconRef::None,
    };
    let err = launch(&app, &LaunchOptions::default()).expect_err("no exec");
    assert!(matches!(err, Error::Launch { .. }), "{err}");
}

#[test]
fn open_with_puts_the_target_in_place_of_the_field_code() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = dir.path().join("out.txt");
    let desktop = dir.path().join("viewer.desktop");
    write(
        &desktop,
        &format!(
            "[Desktop Entry]\nType=Application\nName=Viewer\n\
             Exec=sh -c 'printf \"%%s|\" \"$@\" > {}' sh --view %u\n",
            out.display()
        ),
    );
    let app = AppEntry {
        id: AppId::new("viewer.desktop"),
        name: "Viewer".into(),
        keywords: Vec::new(),
        path: desktop,
        kind: AppKind::DesktopEntry,
        description: None,
        icon: IconRef::None,
    };
    let file = dir.path().join("a file.txt");
    write(&file, "x");
    crate::apps::open_with(&app, OpenTarget::Path(&file)).expect("opened");
    let expected = format!("--view|{}|", file.display());
    let mut text = String::new();
    for _ in 0..100 {
        text = std::fs::read_to_string(&out).unwrap_or_default();
        if text == expected {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(text, expected);

    std::fs::remove_file(&out).expect("removed");
    crate::apps::open_with(&app, OpenTarget::Url("https://example.com/a%20b")).expect("opened");
    for _ in 0..100 {
        text = std::fs::read_to_string(&out).unwrap_or_default();
        if !text.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(text, "--view|https://example.com/a%20b|");

    assert!(crate::apps::open_with(&app, OpenTarget::Url("not a url")).is_err());
    assert!(crate::apps::open_with(&app, OpenTarget::Path(&dir.path().join("missing"))).is_err());
}

#[test]
fn handlers_come_from_mime_types_and_mimeapps_lists() {
    let dir = tempfile::tempdir().expect("tempdir");
    let user = dir.path().join("user");
    let system = dir.path().join("system");
    let app = |name: &str, extra: &str| {
        format!("[Desktop Entry]\nType=Application\nName={name}\nExec=/bin/{name} %f\n{extra}")
    };
    write(
        &user.join("applications/notes.desktop"),
        &app("Notes", "MimeType=text/markdown;\n"),
    );
    write(
        &system.join("applications/editor.desktop"),
        &app("Editor", "MimeType=text/plain;text/x-old-alias;\n"),
    );
    // Opens files, but is not listed in menus.
    write(
        &system.join("applications/viewer.desktop"),
        &app("Viewer", "MimeType=text/plain;\nNoDisplay=true\n"),
    );
    write(
        &system.join("applications/gone.desktop"),
        &app("Gone", "MimeType=text/plain;\nHidden=true\n"),
    );
    write(
        &system.join("applications/images.desktop"),
        &app("Images", "MimeType=image/png;\n"),
    );
    // The user's copy hides the system's association.
    write(
        &user.join("applications/images.desktop"),
        &app("Images", "MimeType=image/jpeg;\n"),
    );
    write(
        &system.join("mime/aliases"),
        "text/x-old-alias text/plain\n",
    );
    write(&system.join("mime/subclasses"), "");

    let env = env_with(vec![user.clone(), system.clone()]);
    let db = mime::MimeDb::load(&env.data_dirs);
    let handlers = handler_entries(&env, &db);
    let ids: Vec<&str> = handlers.iter().map(|(app, _)| app.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "images.desktop",
            "notes.desktop",
            "editor.desktop",
            "viewer.desktop"
        ]
    );
    // Aliases are resolved and repeated types dropped.
    assert_eq!(handlers[2].1, ["text/plain"]);

    let installed = vec![AppEntry {
        name: "Editor (installed)".into(),
        ..handlers[2].0.clone()
    }];
    let lists = [associations::MimeAppsList::parse(
        "[Default Applications]\ntext/plain=viewer.desktop\n",
        |t| db.unalias(t),
    )];
    let markdown = vec!["text/markdown".to_owned(), "text/plain".to_owned()];
    let chosen = choose_handlers(&markdown, &lists, &handlers, &installed);
    assert_eq!(
        chosen.default.as_ref().map(|app| app.id.as_str()),
        Some("viewer.desktop")
    );
    let names: Vec<&str> = chosen
        .suggested
        .iter()
        .map(|app| app.name.as_str())
        .collect();
    assert_eq!(names, ["Notes", "Editor (installed)"]);

    let png = vec!["image/png".to_owned()];
    assert_eq!(
        choose_handlers(&png, &[], &handlers, &installed),
        FileHandlers::default()
    );
}
