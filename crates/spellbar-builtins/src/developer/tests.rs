use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use spellbar_core::protocol::{ListView, Metadata, View};
use spellbar_core::{ActionContext, ActionOutcome, ViewController};

use super::git::{branch, parse_status, remote_url};
use super::*;

#[derive(Default)]
struct FakeHost {
    calls: Mutex<Vec<String>>,
    no_tools: bool,
}

impl FakeHost {
    fn calls(&self) -> Vec<String> {
        self.calls.lock().expect("calls").clone()
    }

    fn record(&self, call: String) {
        self.calls.lock().expect("calls").push(call);
    }
}

impl DeveloperHost for FakeHost {
    fn editor(&self) -> Option<ToolApp> {
        (!self.no_tools).then(|| ToolApp {
            name: "Zed".into(),
            icon: Icon::None,
        })
    }

    fn terminal(&self) -> Option<ToolApp> {
        (!self.no_tools).then(|| ToolApp {
            name: "kitty".into(),
            icon: Icon::None,
        })
    }

    fn open_in_editor(&self, folder: &Path) -> Result<(), String> {
        self.record(format!("editor {}", folder.display()));
        Ok(())
    }

    fn open_in_terminal(&self, folder: &Path) -> Result<(), String> {
        self.record(format!("terminal {}", folder.display()));
        Ok(())
    }

    fn run_in_terminal(&self, command: &[String]) -> Result<(), String> {
        self.record(format!("run {}", command.join(" ")));
        Ok(())
    }

    fn git_status(&self, repository: &Path) -> Option<String> {
        repository.ends_with("app").then(|| {
            "# branch.oid abc\n# branch.head main\n# branch.ab +2 -0\n1 .M N... 100644 100644 100644 a b src/main.rs\n? notes.txt\n".into()
        })
    }

    fn open_url(&self, url: &str) -> Result<(), String> {
        self.record(format!("url {url}"));
        Ok(())
    }

    fn reveal(&self, path: &Path) -> Result<(), String> {
        self.record(format!("reveal {}", path.display()));
        Ok(())
    }

    fn edit_file(&self, path: &Path) -> Result<(), String> {
        self.record(format!("edit {}", path.display()));
        Ok(())
    }
}

fn repository(folder: &Path, head: &str, config: &str) {
    fs::create_dir_all(folder.join(".git")).expect("git folder");
    fs::write(folder.join(".git/HEAD"), head).expect("HEAD");
    fs::write(folder.join(".git/config"), config).expect("config");
}

const ORIGIN: &str = "[core]\n\tbare = false\n[remote \"upstream\"]\n\turl = https://example.org/up/app.git\n[remote \"origin\"]\n\turl = git@github.com:me/app.git\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n";

/// `home/code/app` (a repository with a worktree `home/code/app-wt` and a nested checkout
/// that is ignored), `home/code/tools/cli`, `home/code/web/node_modules/dep` (skipped) and
/// `home/.hidden/secret` (skipped).
fn fixture() -> tempfile::TempDir {
    let home = tempfile::tempdir().expect("home");
    let code = home.path().join("code");
    repository(&code.join("app"), "ref: refs/heads/main\n", ORIGIN);
    repository(&code.join("app/vendor/inner"), "ref: refs/heads/x\n", "");
    repository(
        &code.join("tools/cli"),
        "0123456789abcdef0123456789abcdef01234567\n",
        "",
    );
    repository(
        &code.join("web/node_modules/dep"),
        "ref: refs/heads/main\n",
        "",
    );
    repository(
        &home.path().join(".hidden/secret"),
        "ref: refs/heads/main\n",
        "",
    );
    // A worktree of app: a `.git` file pointing into app's repository.
    let worktree_git = code.join("app/.git/worktrees/app-wt");
    fs::create_dir_all(&worktree_git).expect("worktree");
    fs::write(worktree_git.join("HEAD"), "ref: refs/heads/feature/login\n").expect("HEAD");
    fs::write(worktree_git.join("commondir"), "../..\n").expect("commondir");
    fs::create_dir_all(code.join("app-wt")).expect("worktree folder");
    fs::write(
        code.join("app-wt/.git"),
        format!("gitdir: {}\n", worktree_git.display()),
    )
    .expect(".git file");
    home
}

fn developer(home: &Path, host: Arc<FakeHost>) -> Arc<Developer> {
    Developer::new(host, Some(home.to_path_buf()))
}

fn list(view: &mut dyn ViewController) -> ListView {
    match view.render("") {
        View::List(list) => *list,
        other => panic!("expected a list, got {other:?}"),
    }
}

#[test]
fn reads_heads_and_remotes() {
    assert_eq!(branch("ref: refs/heads/main\n"), Some("main".into()));
    assert_eq!(
        branch("ref: refs/heads/feature/x"),
        Some("feature/x".into())
    );
    assert_eq!(
        branch("0123456789abcdef0123456789abcdef01234567"),
        Some("0123456".into())
    );
    assert_eq!(branch("garbage"), None);
    assert_eq!(remote_url(ORIGIN), Some("git@github.com:me/app.git".into()));
    assert_eq!(
        remote_url("[remote \"fork\"]\n url = /srv/git/app\n"),
        Some("/srv/git/app".into())
    );
    assert_eq!(remote_url("[core]\n"), None);
}

#[test]
fn turns_remotes_into_web_pages() {
    for (remote, page) in [
        (
            "git@github.com:me/app.git",
            Some("https://github.com/me/app"),
        ),
        (
            "https://gitlab.com/group/sub/app.git",
            Some("https://gitlab.com/group/sub/app"),
        ),
        (
            "https://user:token@example.org/me/app",
            Some("https://example.org/me/app"),
        ),
        (
            "ssh://git@git.example.org:2222/me/app.git",
            Some("https://git.example.org/me/app"),
        ),
        ("/srv/git/app.git", None),
        ("C:/repos/app", None),
        ("file:///srv/git/app", None),
    ] {
        assert_eq!(web_url(remote).as_deref(), page, "{remote}");
    }
}

#[test]
fn reads_git_status() {
    let status = parse_status(
        "# branch.oid abc\n# branch.head main\n# branch.upstream origin/main\n# branch.ab +1 -3\n1 M. N... 1 1 1 a b x\n2 R. N... 1 1 1 a b R100 new\told\nu UU N... 1 1 1 1 a b c conflict\n? untracked\n? other\n! ignored\n",
    );
    assert_eq!(
        status,
        Status {
            changed: 3,
            untracked: 2,
            ahead: 1,
            behind: 3
        }
    );
    assert!(status.is_dirty());
    assert!(!parse_status("# branch.head main\n").is_dirty());
}

#[test]
fn finds_repositories_below_the_default_folders() {
    let home = fixture();
    let developer = developer(home.path(), Arc::new(FakeHost::default()));
    assert_eq!(developer.roots(), vec![home.path().join("code")]);
    developer.scan();
    let (projects, scanned) = developer.projects();
    assert!(scanned);
    let mut found: Vec<(String, Option<String>)> = projects
        .iter()
        .map(|project| (project.name.clone(), project.branch.clone()))
        .collect();
    found.sort();
    assert_eq!(
        found,
        vec![
            ("app".into(), Some("main".into())),
            ("app-wt".into(), Some("feature/login".into())),
            ("cli".into(), Some("0123456".into())),
        ]
    );
    let worktree = projects
        .iter()
        .find(|project| project.name == "app-wt")
        .expect("worktree");
    assert_eq!(
        worktree.remote.as_deref(),
        Some("git@github.com:me/app.git")
    );
    let app = home.path().join("code/app");
    assert_eq!(
        developer.status(&app),
        Some(Status {
            changed: 1,
            untracked: 1,
            ahead: 2,
            behind: 0
        })
    );
}

#[test]
fn the_home_folder_is_the_default_without_project_folders() {
    let home = tempfile::tempdir().expect("home");
    assert_eq!(
        default_roots(Some(home.path())),
        vec![home.path().to_path_buf()]
    );
    assert!(default_roots(None).is_empty());
}

#[test]
fn configured_folders_replace_the_defaults() {
    let home = fixture();
    let developer = developer(home.path(), Arc::new(FakeHost::default()));
    developer.scan();
    assert_eq!(developer.projects().0.len(), 3);
    developer.set_roots(vec!["~/code/tools".into()]);
    assert_eq!(developer.roots(), vec![home.path().join("code/tools")]);
    let (projects, scanned) = developer.projects();
    assert!(projects.is_empty());
    assert!(!scanned);
    developer.scan();
    let names: Vec<String> = developer
        .projects()
        .0
        .iter()
        .map(|project| project.name.clone())
        .collect();
    assert_eq!(names, vec!["cli"]);
}

#[test]
fn projects_open_in_the_editor_and_terminal() {
    let home = fixture();
    let host = Arc::new(FakeHost::default());
    let developer = developer(home.path(), host.clone());
    let mut view = ProjectsView::new(Arc::clone(&developer));
    let loading = list(&mut view);
    assert!(loading.loading);
    assert!(loading.empty.is_none());
    developer.scan();
    let rendered = list(&mut view);
    assert!(!rendered.loading);
    let app_path = home.path().join("code").join("app");
    let app = rendered.sections[0]
        .items
        .iter()
        .find(|item| item.title == "app")
        .expect("app");
    let actions: Vec<&str> = app.actions.iter().map(|a| a.title.as_str()).collect();
    assert_eq!(
        &actions[..3],
        &["Open in Zed", "Open in kitty", "Open Repository Page"]
    );
    assert_eq!(
        app.subtitle.as_deref(),
        Some(format!("~{}code", std::path::MAIN_SEPARATOR).as_str())
    );
    let detail = app.detail.clone().expect("detail");
    assert!(detail.metadata.contains(&Metadata::Label {
        title: "Changes".into(),
        text: "1 changed, 1 untracked".into()
    }));
    assert!(detail.metadata.contains(&Metadata::Link {
        title: "Remote".into(),
        text: "git@github.com:me/app.git".into(),
        url: "https://github.com/me/app".into()
    }));

    let id = app.id.clone();
    let context = ActionContext::default();
    for action in ["open-editor", "open-terminal", "open-remote", "reveal"] {
        let outcome = view
            .perform(&id, action, &context)
            .expect(action)
            .into_action();
        assert_eq!(outcome, Some(ActionOutcome::Close));
    }
    assert_eq!(
        host.calls(),
        vec![
            format!("editor {}", app_path.display()),
            format!("terminal {}", app_path.display()),
            "url https://github.com/me/app".into(),
            format!("reveal {}", app_path.display()),
        ]
    );
    assert_eq!(
        view.perform(&id, "copy-path", &context)
            .expect("copy")
            .into_action(),
        Some(ActionOutcome::CopyText {
            text: app_path.to_string_lossy().into_owned()
        })
    );
}

#[test]
fn without_an_editor_projects_open_as_folders() {
    let home = fixture();
    let host = Arc::new(FakeHost {
        no_tools: true,
        ..FakeHost::default()
    });
    let developer = developer(home.path(), host);
    developer.scan();
    let mut view = ProjectsView::new(developer);
    let rendered = list(&mut view);
    let first = &rendered.sections[0].items[0];
    assert_eq!(first.actions[0].title, "Open Folder");
    assert!(
        first
            .actions
            .iter()
            .all(|action| action.id != "open-terminal")
    );
}

#[test]
fn an_empty_scan_says_where_it_looked() {
    let home = tempfile::tempdir().expect("home");
    fs::create_dir(home.path().join("Projects")).expect("projects");
    let developer = developer(home.path(), Arc::new(FakeHost::default()));
    developer.scan();
    let mut view = ProjectsView::new(developer);
    let empty = list(&mut view).empty.expect("empty view");
    assert_eq!(
        empty.description.as_deref(),
        Some(
            format!(
                "No git repositories in ~{}Projects. Choose project folders in Settings › Developer.",
                std::path::MAIN_SEPARATOR
            )
            .as_str()
        )
    );
}

#[test]
fn ssh_hosts_connect_in_the_terminal() {
    let home = tempfile::tempdir().expect("home");
    fs::create_dir(home.path().join(".ssh")).expect(".ssh");
    let config = home.path().join(".ssh").join("config");
    fs::write(
        &config,
        "Host web\n  HostName web.example.com\n  User deploy\n  ProxyJump bastion\nHost bastion\n  HostName 10.0.0.1\n",
    )
    .expect("config");
    let host = Arc::new(FakeHost::default());
    let developer = developer(home.path(), host.clone());
    let mut view = SshHostsView::new(developer);
    let rendered = list(&mut view);
    let items = &rendered.sections[0].items;
    assert_eq!(items[0].title, "web");
    assert_eq!(items[0].subtitle.as_deref(), Some("deploy@web.example.com"));
    assert_eq!(items[0].actions[0].title, "Connect in kitty");
    let context = ActionContext::default();
    view.perform("web", "connect", &context).expect("connect");
    view.perform("web", "edit-config", &context).expect("edit");
    assert_eq!(
        host.calls(),
        vec![
            "run ssh web".to_owned(),
            format!("edit {}", config.display())
        ]
    );
    assert_eq!(
        view.perform("bastion", "copy-command", &context)
            .expect("copy")
            .into_action(),
        Some(ActionOutcome::CopyText {
            text: "ssh bastion".into()
        })
    );
}

#[test]
fn glyphs_are_known() {
    let known = crate::testing::known_glyphs();
    for name in ["git-branch", "server"] {
        assert!(known.contains(name), "{name}");
    }
}

#[test]
fn skips_what_cannot_hold_projects() {
    let home = fixture();
    let found = git::find(&[home.path().to_path_buf()]);
    let paths: Vec<PathBuf> = found.into_iter().map(|project| project.path).collect();
    assert!(
        !paths.iter().any(|path| path.ends_with("dep")
            || path.ends_with("secret")
            || path.ends_with("inner"))
    );
    assert_eq!(paths.len(), 3);
}

#[test]
fn an_empty_scan_of_the_home_folder_names_it() {
    let home = tempfile::tempdir().expect("home");
    let developer = developer(home.path(), Arc::new(FakeHost::default()));
    developer.scan();
    let mut view = ProjectsView::new(developer);
    let empty = list(&mut view).empty.expect("empty view");
    assert_eq!(
        empty.description.as_deref(),
        Some(
            "No git repositories in your home folder. Choose project folders in Settings › Developer."
        )
    );
}
