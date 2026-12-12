//! SSH hosts from the user's SSH config, `~/.ssh/config`, with the files it includes.

use std::path::{Path, PathBuf};

/// How deep `Include` may nest, against include loops.
const MAX_INCLUDE_DEPTH: usize = 16;

/// A host the SSH config names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshHost {
    /// The name after `Host`, what `ssh` is run with.
    pub alias: String,
    /// `HostName`, the real address.
    pub host_name: Option<String>,
    /// `User`.
    pub user: Option<String>,
    /// `Port`.
    pub port: Option<u16>,
    /// `IdentityFile`.
    pub identity_file: Option<String>,
    /// `ProxyJump`.
    pub proxy_jump: Option<String>,
    /// The file that names it.
    pub file: PathBuf,
}

impl SshHost {
    /// `user@host:port`, as far as the config tells.
    pub fn address(&self) -> String {
        let mut text = String::new();
        if let Some(user) = &self.user {
            text.push_str(user);
            text.push('@');
        }
        text.push_str(self.host_name.as_deref().unwrap_or(&self.alias));
        if let Some(port) = self.port.filter(|port| *port != 22) {
            text.push(':');
            text.push_str(&port.to_string());
        }
        text
    }
}

/// The hosts of the config at `path`, in the order they appear, each once. Patterns
/// (`Host *`, `Host *.example.com`, `!bastion`) are not hosts one can connect to and are
/// left out. `ssh_dir` is where relative `Include` paths start, `~/.ssh` for the user's
/// config.
pub fn read(path: &Path, ssh_dir: &Path, home: Option<&Path>) -> Vec<SshHost> {
    let mut hosts: Vec<SshHost> = Vec::new();
    read_file(path, ssh_dir, home, 0, &mut hosts);
    hosts
}

fn read_file(
    path: &Path,
    ssh_dir: &Path,
    home: Option<&Path>,
    depth: usize,
    hosts: &mut Vec<SshHost>,
) {
    if depth > MAX_INCLUDE_DEPTH {
        return;
    }
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    // The hosts of the block being read, by index into `hosts`.
    let mut current: Vec<usize> = Vec::new();
    for line in text.lines() {
        let Some((key, value)) = split(line) else {
            continue;
        };
        match key.to_ascii_lowercase().as_str() {
            "host" => {
                current.clear();
                for alias in words(value) {
                    if alias.contains(['*', '?', '!']) {
                        continue;
                    }
                    // A host named by several blocks is one host; as in `ssh`, the first
                    // value of each setting wins.
                    if let Some(at) = hosts.iter().position(|host| host.alias == alias) {
                        current.push(at);
                        continue;
                    }
                    current.push(hosts.len());
                    hosts.push(SshHost {
                        alias,
                        host_name: None,
                        user: None,
                        port: None,
                        identity_file: None,
                        proxy_jump: None,
                        file: path.to_path_buf(),
                    });
                }
            }
            // Settings under `Match` apply on conditions; none of them name hosts.
            "match" => current.clear(),
            "include" => {
                for pattern in words(value) {
                    for included in expand(&pattern, ssh_dir, home) {
                        read_file(&included, ssh_dir, home, depth + 1, hosts);
                    }
                }
            }
            setting => {
                let value = words(value).into_iter().next().unwrap_or_default();
                for &at in &current {
                    let host = &mut hosts[at];
                    let slot = match setting {
                        "hostname" => &mut host.host_name,
                        "user" => &mut host.user,
                        "identityfile" => &mut host.identity_file,
                        "proxyjump" => &mut host.proxy_jump,
                        "port" => {
                            if host.port.is_none() {
                                host.port = value.parse().ok();
                            }
                            continue;
                        }
                        _ => continue,
                    };
                    // The first value given wins.
                    if slot.is_none() {
                        *slot = Some(value.clone());
                    }
                }
            }
        }
    }
}

/// `Key value`, `Key=value` or `Key = value`; `None` for blank lines and comments.
fn split(line: &str) -> Option<(&str, &str)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let end = line.find(|c: char| c.is_whitespace() || c == '=')?;
    let (key, rest) = line.split_at(end);
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('=').unwrap_or(rest).trim();
    Some((key, rest))
}

/// The words of a value; double quotes keep spaces.
fn words(value: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    for c in value.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            c => word.push(c),
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

/// The files an `Include` pattern names: `~` is the home folder, relative paths start in
/// `ssh_dir`, and `*` and `?` match within a file or folder name.
fn expand(pattern: &str, ssh_dir: &Path, home: Option<&Path>) -> Vec<PathBuf> {
    let path = match (pattern.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => home.join(rest),
        _ if Path::new(pattern).is_absolute() => PathBuf::from(pattern),
        _ => ssh_dir.join(pattern),
    };
    let mut matches = vec![PathBuf::new()];
    for component in path.components() {
        let part = component.as_os_str().to_string_lossy();
        if !part.contains(['*', '?']) {
            for found in &mut matches {
                found.push(component.as_os_str());
            }
            continue;
        }
        let mut next = Vec::new();
        for folder in &matches {
            let Ok(entries) = std::fs::read_dir(folder) else {
                continue;
            };
            let mut names: Vec<PathBuf> = entries
                .flatten()
                .filter(|entry| {
                    entry
                        .file_name()
                        .to_str()
                        .is_some_and(|name| glob(&part, name))
                })
                .map(|entry| entry.path())
                .collect();
            // Matches are read in name order, as `ssh` does.
            names.sort();
            next.extend(names);
        }
        matches = next;
    }
    matches.retain(|path| path.is_file());
    matches
}

/// Whether `name` matches `pattern` with `*` and `?`.
fn glob(pattern: &str, name: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let name: Vec<char> = name.chars().collect();
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == name[n]) {
            p += 1;
            n += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, n));
            p += 1;
        } else if let Some((star_p, star_n)) = star {
            p = star_p + 1;
            n = star_n + 1;
            star = Some((star_p, star_n + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        assert!(glob("*.conf", "work.conf"));
        assert!(glob("host?", "host1"));
        assert!(glob("*", "anything"));
        assert!(!glob("*.conf", "work.config"));
        assert!(glob("a*b*c", "aXXbYYc"));
        assert!(!glob("a*b*c", "aXXbYY"));
    }

    #[test]
    fn splits_lines() {
        assert_eq!(split("  Host  web db"), Some(("Host", "web db")));
        assert_eq!(split("Port=2222"), Some(("Port", "2222")));
        assert_eq!(split("User = deploy"), Some(("User", "deploy")));
        assert_eq!(split("# comment"), None);
        assert_eq!(
            words(r#""/path/with space/key" other"#),
            vec!["/path/with space/key".to_owned(), "other".to_owned()]
        );
    }

    #[test]
    fn reads_hosts_with_includes() {
        let home = tempfile::tempdir().expect("home");
        let ssh = home.path().join(".ssh");
        std::fs::create_dir_all(ssh.join("config.d")).expect("dirs");
        std::fs::write(
            ssh.join("config"),
            "# My hosts
Include config.d/*.conf
Include ~/.ssh/missing

Host web web-alias
    HostName web.example.com
    User deploy
    Port 2222
    IdentityFile ~/.ssh/id_web

Host *.internal !bastion
    User ops

Match host db exec \"true\"
    User nobody

Host *
    ServerAliveInterval 30
",
        )
        .expect("config");
        std::fs::write(
            ssh.join("config.d/work.conf"),
            "Host bastion\n  HostName=10.0.0.1\n  ProxyJump none\nHost web\n  User first-wins\n",
        )
        .expect("work");
        std::fs::write(
            ssh.join("config.d/loop.conf"),
            "Include config.d/loop.conf\n",
        )
        .expect("loop");
        let hosts = read(&ssh.join("config"), &ssh, Some(home.path()));
        let aliases: Vec<&str> = hosts.iter().map(|host| host.alias.as_str()).collect();
        assert_eq!(aliases, vec!["bastion", "web", "web-alias"]);
        let bastion = &hosts[0];
        assert_eq!(bastion.host_name.as_deref(), Some("10.0.0.1"));
        assert_eq!(bastion.file, ssh.join("config.d/work.conf"));
        let web = &hosts[1];
        assert_eq!(web.user.as_deref(), Some("first-wins"));
        assert_eq!(web.address(), "first-wins@web.example.com:2222");
        let alias = &hosts[2];
        assert_eq!(alias.address(), "deploy@web.example.com:2222");
        assert_eq!(alias.identity_file.as_deref(), Some("~/.ssh/id_web"));
    }

    #[test]
    fn a_missing_config_has_no_hosts() {
        let dir = tempfile::tempdir().expect("dir");
        assert!(read(&dir.path().join("config"), dir.path(), None).is_empty());
    }
}
