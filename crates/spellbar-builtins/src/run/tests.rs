use std::sync::Mutex;

use super::*;

#[derive(Default)]
struct Host {
    calls: Mutex<Vec<String>>,
}

impl Host {
    #[cfg(unix)]
    fn calls(&self) -> Vec<String> {
        self.calls.lock().expect("lock").clone()
    }
}

impl RunHost for Host {
    fn run(&self, command: &str) -> Result<(), String> {
        self.calls
            .lock()
            .expect("lock")
            .push(format!("run {command}"));
        if command == "fail" {
            return Err("no such command".into());
        }
        Ok(())
    }
    fn run_in_terminal(&self, command: &str) -> Result<(), String> {
        self.calls
            .lock()
            .expect("lock")
            .push(format!("terminal {command}"));
        Ok(())
    }
    fn open_path(&self, path: &Path) -> Result<(), String> {
        self.calls
            .lock()
            .expect("lock")
            .push(format!("open {}", path.display()));
        Ok(())
    }
    fn open_url(&self, url: &str) -> Result<(), String> {
        self.calls.lock().expect("lock").push(format!("url {url}"));
        Ok(())
    }
}

fn vars(name: &str) -> Option<String> {
    match name {
        "HOME" => Some("/home/me".into()),
        "PROJECT" => Some("spellbar".into()),
        _ => None,
    }
}

#[test]
fn expands_home_and_variables() {
    let home = Some(Path::new("/home/me"));
    assert_eq!(expand("~/x", home, &vars), "/home/me/x");
    assert_eq!(expand("~", home, &vars), "/home/me");
    assert_eq!(expand("~other", home, &vars), "~other");
    assert_eq!(
        expand("$HOME/src/${PROJECT}", home, &vars),
        "/home/me/src/spellbar"
    );
    assert_eq!(expand("$NOPE/x $ ${", home, &vars), "$NOPE/x $ ${");
    assert_eq!(expand("prix 5€ $HOME", None, &vars), "prix 5€ /home/me");
}

#[test]
fn classifies_links_paths_and_commands() {
    // Absolute paths: Windows ones start with a drive.
    let root = if cfg!(windows) { "C:" } else { "" };
    let absolute = |path: &str| PathBuf::from(format!("{root}{path}"));
    let home = absolute("/home/me");
    let home = Some(home.as_path());
    let vars = |name: &str| (name == "HOME").then(|| format!("{root}/home/me"));
    let fs = |path: &Path| {
        if path == absolute("/home/me/Documents") || path == absolute("/home/me/notes.txt") {
            Some(false)
        } else if path == absolute("/usr/bin/htop") {
            Some(true)
        } else {
            None
        }
    };
    let target = |line: &str| classify(line, home, &vars, &fs);
    assert_eq!(
        target("https://example.com"),
        Target::Url("https://example.com".into())
    );
    assert_eq!(
        target("ms-settings:display"),
        Target::Url("ms-settings:display".into())
    );
    assert_eq!(target("mailto:a@b.c"), Target::Url("mailto:a@b.c".into()));
    assert_eq!(
        target("localhost:3000"),
        Target::Command("localhost:3000".into())
    );
    assert_eq!(
        target("echo https://x"),
        Target::Command("echo https://x".into())
    );
    assert_eq!(
        target("~/Documents"),
        Target::Path(absolute("/home/me/Documents"))
    );
    assert_eq!(
        target("$HOME/notes.txt"),
        Target::Path(absolute("/home/me/notes.txt"))
    );
    let htop = format!("{root}/usr/bin/htop");
    assert_eq!(target(&htop), Target::Command(htop.clone()));
    assert_eq!(target("ls -la"), Target::Command("ls -la".into()));
    assert_eq!(target("~/missing"), Target::Command("~/missing".into()));
}

// The run dialog tests use Unix paths for the fake PATH and home, so they run only there.
#[cfg(unix)]
mod view {
    use spellbar_core::protocol::{ListView, View};

    use super::*;

    fn render(view: &mut RunView, query: &str) -> ListView {
        match view.render(query) {
            View::List(list) => *list,
            other => panic!("expected a list, got {other:?}"),
        }
    }

    fn rows(list: &ListView) -> Vec<(String, String)> {
        list.sections
            .iter()
            .flat_map(|section| {
                section
                    .items
                    .iter()
                    .map(|item| (item.id.clone(), item.title.clone()))
            })
            .collect()
    }

    #[test]
    fn the_view_completes_runs_and_remembers() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let bin = dir.path().join("bin");
        std::fs::create_dir(&bin).expect("mkdir");
        for name in ["acme-tool", "acme-other"] {
            let path = bin.join(name);
            std::fs::write(&path, "#!/bin/sh\n").expect("write");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        }
        std::fs::create_dir(dir.path().join("Projects")).expect("mkdir");
        let host = Arc::new(Host::default());
        let service =
            RunService::for_tests(host.clone(), dir.path().to_path_buf(), bin.into_os_string());
        let mut view = RunView::new(Arc::clone(&service));

        // Nothing typed and nothing ran: the hint.
        assert!(render(&mut view, "").sections.is_empty());

        let list = render(&mut view, "acme-t");
        assert_eq!(
            rows(&list),
            [
                ("line".to_owned(), "acme-t".to_owned()),
                ("completion:0".to_owned(), "acme-tool".to_owned())
            ]
        );
        // Tab on the typed line completes the only completion.
        let outcome = view
            .perform("line", COMPLETE, &ActionContext::default())
            .expect("completes");
        assert_eq!(
            outcome.into_action(),
            Some(ActionOutcome::SetQuery {
                query: "acme-tool ".into()
            })
        );
        // Two completions: Tab fills their common start.
        render(&mut view, "ac");
        let outcome = view
            .perform("line", COMPLETE, &ActionContext::default())
            .expect("completes");
        assert_eq!(
            outcome.into_action(),
            Some(ActionOutcome::SetQuery {
                query: "acme-".into()
            })
        );
        // Paths relative to home.
        let list = render(&mut view, "ls ./Pro");
        assert_eq!(rows(&list)[1].1, "ls ./Projects/");

        // Running closes the bar and remembers; a terminal keeps the window.
        render(&mut view, "echo hi");
        let outcome = view
            .perform("line", RUN, &ActionContext::default())
            .expect("runs");
        assert_eq!(outcome.into_action(), Some(ActionOutcome::Close));
        render(&mut view, "htop");
        view.perform("line", RUN_IN_TERMINAL, &ActionContext::default())
            .expect("runs in a terminal");
        render(&mut view, "~/Projects");
        view.perform("line", OPEN, &ActionContext::default())
            .expect("opens");
        assert_eq!(
            host.calls(),
            [
                "run echo hi".to_owned(),
                "terminal htop".to_owned(),
                format!("open {}", dir.path().join("Projects").display())
            ]
        );

        // A failure is reported and not remembered.
        render(&mut view, "fail");
        assert!(
            view.perform("line", RUN, &ActionContext::default())
                .is_err()
        );

        let list = render(&mut view, "");
        assert_eq!(
            rows(&list)
                .into_iter()
                .map(|(_, title)| title)
                .collect::<Vec<_>>(),
            ["~/Projects", "htop", "echo hi"]
        );
        // History is searched and can be edited or forgotten.
        let list = render(&mut view, "ech");
        assert_eq!(
            rows(&list)[1],
            ("history:0".to_owned(), "echo hi".to_owned())
        );
        let outcome = view
            .perform("history:0", COMPLETE, &ActionContext::default())
            .expect("edits");
        assert_eq!(
            outcome.into_action(),
            Some(ActionOutcome::SetQuery {
                query: "echo hi".into()
            })
        );
        view.perform("history:0", FORGET, &ActionContext::default())
            .expect("forgets");
        assert_eq!(service.history().commands(), ["~/Projects", "htop"]);
    }
}

#[test]
fn the_command_opens_from_the_run_scope() {
    let service = RunService::new(Arc::new(Host::default()), None);
    let provider = commands(&service);
    let scopes = spellbar_core::Provider::scopes(&provider);
    assert_eq!(scopes[0].keywords, [">"]);
    assert_eq!(
        scopes[0].target,
        ScopeTarget::Command(ItemId::new(PROVIDER, "run"))
    );
}
