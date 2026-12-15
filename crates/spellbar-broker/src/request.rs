//! What a plugin asks to do, and whether a set of capabilities covers it.

use std::path::{Component, Path, PathBuf};

use globset::GlobBuilder;
use regex::Regex;
use spellbar_plugin::Capabilities;
use spellbar_plugin::manifest::ClipboardAccess;

/// A privileged request from plugin code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Connect to a host.
    Network {
        /// Host name, lowercase.
        host: String,
        /// Port, when the URL names one.
        port: Option<u16>,
    },
    /// Read a file (absolute path).
    FsRead(PathBuf),
    /// Change or create a file (absolute path).
    FsWrite(PathBuf),
    /// Read or write the clipboard.
    Clipboard(ClipboardAccess),
    /// Read clipboard history.
    ClipboardHistory,
    /// Run a program.
    Shell {
        /// The executable as the plugin named it.
        cmd: String,
        /// Its arguments.
        args: Vec<String>,
    },
    /// Read the selected text.
    Selection,
    /// List apps.
    Apps,
    /// Read or move windows.
    Windows,
    /// Show a notification.
    Notifications,
    /// Read CPU, memory and network use.
    SystemStats,
    /// Use Spellbar's AI model: the on-device one unless the user picked a provider.
    Ai,
    /// Offer tools to the model.
    AiTools,
    /// Sign in with a provider.
    OAuth {
        /// The provider's host.
        provider: String,
    },
}

impl Request {
    /// The manifest key of the capability this request needs.
    pub fn capability(&self) -> &'static str {
        match self {
            Self::Network { .. } => "network",
            Self::FsRead(_) => "fs.read",
            Self::FsWrite(_) => "fs.write",
            Self::Clipboard(_) => "clipboard",
            Self::ClipboardHistory => "clipboard.history",
            Self::Shell { .. } => "shell",
            Self::Selection => "selection",
            Self::Apps => "apps",
            Self::Windows => "windows",
            Self::Notifications => "notifications",
            Self::SystemStats => "system.stats",
            Self::Ai => "ai",
            Self::AiTools => "ai.tools",
            Self::OAuth { .. } => "oauth",
        }
    }

    /// What exactly was asked, for the audit log. Never contents, only where and what.
    pub fn detail(&self) -> String {
        match self {
            Self::Network { host, port } => match port {
                Some(port) => format!("{host}:{port}"),
                None => host.clone(),
            },
            Self::FsRead(path) | Self::FsWrite(path) => path.display().to_string(),
            Self::Clipboard(ClipboardAccess::Read) => "read".into(),
            Self::Clipboard(ClipboardAccess::Write) => "write".into(),
            Self::Shell { cmd, args } => {
                let mut line = cmd.clone();
                for arg in args {
                    line.push(' ');
                    line.push_str(arg);
                }
                line
            }
            Self::OAuth { provider } => provider.clone(),
            Self::ClipboardHistory
            | Self::Selection
            | Self::Apps
            | Self::Windows
            | Self::Notifications
            | Self::SystemStats
            | Self::Ai
            | Self::AiTools => String::new(),
        }
    }
}

/// Whether `capabilities` cover `request`. `home` expands `~` in file globs.
pub fn covers(capabilities: &Capabilities, request: &Request, home: &Path) -> bool {
    match request {
        Request::Network { host, port } => capabilities
            .network
            .iter()
            .any(|pattern| host_matches(pattern, host, *port)),
        Request::FsRead(path) => path_matches(&capabilities.fs_read, path, home),
        Request::FsWrite(path) => path_matches(&capabilities.fs_write, path, home),
        Request::Clipboard(access) => capabilities.clipboard.contains(access),
        Request::ClipboardHistory => capabilities.clipboard_history,
        Request::Shell { cmd, args } => capabilities.shell.iter().any(|rule| {
            if rule.cmd != *cmd {
                return false;
            }
            let joined = args.join(" ");
            match &rule.args {
                None => args.is_empty(),
                Some(pattern) => Regex::new(&format!("^(?:{pattern})$"))
                    .is_ok_and(|regex| regex.is_match(&joined)),
            }
        }),
        Request::Selection => capabilities.selection,
        Request::Apps => capabilities.apps,
        Request::Windows => capabilities.windows,
        Request::Notifications => capabilities.notifications,
        Request::SystemStats => capabilities.system_stats,
        Request::Ai => capabilities.ai,
        Request::AiTools => capabilities.ai_tools,
        Request::OAuth { provider } => capabilities
            .oauth
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(provider)),
    }
}

/// `*` matches any host; `*.example.com` its subdomains (not `example.com` itself); a
/// pattern with a port only that port, one without any port.
fn host_matches(pattern: &str, host: &str, port: Option<u16>) -> bool {
    if pattern == "*" {
        return true;
    }
    let (pattern_host, pattern_port) = match pattern.rsplit_once(':') {
        Some((pattern_host, pattern_port)) => (pattern_host, pattern_port.parse::<u16>().ok()),
        None => (pattern, None),
    };
    if pattern_port.is_some() && pattern_port != port {
        return false;
    }
    let host = host.to_ascii_lowercase();
    match pattern_host.strip_prefix("*.") {
        Some(domain) => host
            .strip_suffix(domain)
            .is_some_and(|rest| rest.len() > 1 && rest.ends_with('.')),
        None => host == pattern_host,
    }
}

/// Paths are compared after removing `.` and refusing `..`, so a request cannot climb out
/// of a granted folder. `*` stays within a folder, `**` crosses folders.
fn path_matches(globs: &[String], path: &Path, home: &Path) -> bool {
    if !path.is_absolute() || path.components().any(|part| part == Component::ParentDir) {
        return false;
    }
    let path: PathBuf = path
        .components()
        .filter(|part| *part != Component::CurDir)
        .collect();
    globs.iter().any(|glob| {
        let expanded = if glob == "~" {
            format!("{}/**", home.display())
        } else if let Some(rest) = glob.strip_prefix("~/") {
            format!("{}/{rest}", home.display())
        } else {
            glob.clone()
        };
        GlobBuilder::new(&expanded)
            .literal_separator(true)
            .build()
            .is_ok_and(|glob| glob.compile_matcher().is_match(&path))
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn capabilities(value: serde_json::Value) -> Capabilities {
        serde_json::from_value(value).expect("capabilities")
    }

    fn network(host: &str, port: Option<u16>) -> Request {
        Request::Network {
            host: host.into(),
            port,
        }
    }

    #[test]
    fn hosts() {
        let caps = capabilities(
            json!({ "network": ["api.github.com", "*.example.org", "localhost:8080"] }),
        );
        let home = Path::new("/home/ada");
        for (request, allowed) in [
            (network("api.github.com", None), true),
            (network("API.GitHub.com", Some(443)), true),
            (network("github.com", None), false),
            (network("evil-api.github.com", None), false),
            (network("a.example.org", None), true),
            (network("a.b.example.org", None), true),
            (network("example.org", None), false),
            (network("badexample.org", None), false),
            (network("localhost", Some(8080)), true),
            (network("localhost", Some(9000)), false),
        ] {
            assert_eq!(covers(&caps, &request, home), allowed, "{request:?}");
        }
        let any = capabilities(json!({ "network": ["*"] }));
        assert!(covers(&any, &network("anything.test", Some(1)), home));
    }

    /// An absolute path from a Unix-style one: on Windows absolute paths start with a drive.
    fn absolute(path: &str) -> String {
        if cfg!(windows) {
            format!("C:{path}")
        } else {
            path.to_owned()
        }
    }

    #[test]
    fn files() {
        let caps = capabilities(json!({
            "fs.read": ["~/Documents/**/*.md", absolute("/etc/hosts")],
            "fs.write": ["~/Notes/*"]
        }));
        let home = absolute("/home/ada");
        let home = Path::new(&home);
        let read = |path: &str| covers(&caps, &Request::FsRead(absolute(path).into()), home);
        let write = |path: &str| covers(&caps, &Request::FsWrite(absolute(path).into()), home);
        assert!(read("/home/ada/Documents/a.md"));
        assert!(read("/home/ada/Documents/deep/er/b.md"));
        assert!(read("/home/ada/Documents/./c.md"));
        assert!(!read("/home/ada/Documents/a.txt"));
        assert!(!read("/home/ada/Documents/../.ssh/id.md"));
        assert!(!covers(
            &caps,
            &Request::FsRead("Documents/a.md".into()),
            home
        ));
        assert!(read("/etc/hosts"));
        assert!(!read("/etc/passwd"));
        assert!(write("/home/ada/Notes/today.txt"));
        assert!(!write("/home/ada/Notes/sub/today.txt"));
        assert!(!write("/home/ada/Documents/a.md"));
        let all = capabilities(json!({ "fs.read": ["~"] }));
        assert!(read_with(&all, "/home/ada/x/y", home));
        assert!(!read_with(&all, "/home/bob/x", home));
    }

    fn read_with(caps: &Capabilities, path: &str, home: &Path) -> bool {
        covers(caps, &Request::FsRead(absolute(path).into()), home)
    }

    /// Windows paths use either separator, in the request and in the home folder.
    #[cfg(windows)]
    #[test]
    fn windows_paths() {
        let caps = capabilities(json!({ "fs.read": ["~/Documents/**/*.md"] }));
        let home = Path::new(r"C:\Users\ada");
        assert!(read_with(&caps, r"\Users\ada\Documents\a.md", home));
        assert!(covers(
            &caps,
            &Request::FsRead(r"C:/Users/ada/Documents/deep/b.md".into()),
            home
        ));
        assert!(!read_with(&caps, r"\Users\ada\Documents\..\a.md", home));
        assert!(!covers(
            &caps,
            &Request::FsRead(r"\Users\ada\Documents\a.md".into()),
            home
        ));
    }

    #[test]
    fn programs() {
        let caps = capabilities(json!({
            "shell": [{ "cmd": "git", "args": "(status|log)( .*)?" }, { "cmd": "uptime" }]
        }));
        let home = Path::new("/");
        let shell = |cmd: &str, args: &[&str]| {
            covers(
                &caps,
                &Request::Shell {
                    cmd: cmd.into(),
                    args: args.iter().map(|arg| (*arg).to_owned()).collect(),
                },
                home,
            )
        };
        assert!(shell("git", &["status"]));
        assert!(shell("git", &["log", "--oneline"]));
        assert!(!shell("git", &["push"]));
        assert!(!shell("git", &["statusx"]));
        assert!(!shell("git", &["status;", "rm"]));
        assert!(shell("uptime", &[]));
        assert!(!shell("uptime", &["-p"]));
        assert!(!shell("rm", &[]));
    }

    #[test]
    fn switches_and_lists() {
        let caps = capabilities(json!({
            "clipboard": ["write"], "notifications": true, "oauth": ["github.com"]
        }));
        let home = Path::new("/");
        assert!(covers(
            &caps,
            &Request::Clipboard(ClipboardAccess::Write),
            home
        ));
        assert!(!covers(
            &caps,
            &Request::Clipboard(ClipboardAccess::Read),
            home
        ));
        assert!(!covers(&caps, &Request::ClipboardHistory, home));
        assert!(covers(&caps, &Request::Notifications, home));
        assert!(!covers(&caps, &Request::Selection, home));
        assert!(!covers(&caps, &Request::SystemStats, home));
        assert!(covers(
            &caps,
            &Request::OAuth {
                provider: "GitHub.com".into()
            },
            home
        ));
        assert!(!covers(
            &caps,
            &Request::OAuth {
                provider: "gitlab.com".into()
            },
            home
        ));
    }

    #[test]
    fn details_name_the_target_not_the_content() {
        assert_eq!(
            network("api.github.com", Some(8443)).detail(),
            "api.github.com:8443"
        );
        assert_eq!(Request::Clipboard(ClipboardAccess::Write).detail(), "write");
        assert_eq!(
            Request::Shell {
                cmd: "git".into(),
                args: vec!["log".into(), "-1".into()]
            }
            .detail(),
            "git log -1"
        );
        assert_eq!(Request::Selection.capability(), "selection");
    }
}
