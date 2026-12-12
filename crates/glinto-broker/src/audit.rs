//! The audit log behind the privacy dashboard (EXT-11): one JSON line per privileged request,
//! in `plugin-audit.log` in the data folder, rotated by size.
//!
//! Entries name what was reached (a host, a path, a program, "write" for the clipboard),
//! never contents. The log is append-only: entries are never edited, and old ones leave only
//! by rotation, which keeps the current file and [`AuditLog::KEEP`] older ones of at most
//! [`AuditLog::MAX_BYTES`] each (`plugin-audit.log.1` is the newest of those).

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use glinto_plugin::PluginId;
use serde::{Deserialize, Serialize};

/// One decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntry {
    /// Milliseconds since the Unix epoch.
    pub time: u64,
    /// The plugin.
    pub plugin: String,
    /// The capability key: `network`, `clipboard`, ...
    pub capability: String,
    /// What exactly: a host, a path, `write`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// Whether it was allowed.
    pub allowed: bool,
    /// Why it was denied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// The log file and its rotated predecessors.
#[derive(Debug)]
pub struct AuditLog {
    path: PathBuf,
    max_bytes: u64,
    keep: usize,
    file: Option<File>,
    size: u64,
}

impl AuditLog {
    /// Size at which the log rotates.
    pub const MAX_BYTES: u64 = 1024 * 1024;
    /// Rotated files kept besides the current one.
    pub const KEEP: usize = 3;

    /// The log at `path` with the default limits. Nothing is opened until the first entry.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self::with_limits(path, Self::MAX_BYTES, Self::KEEP)
    }

    /// The log at `path`, rotating at `max_bytes` and keeping `keep` older files.
    pub fn with_limits(path: impl Into<PathBuf>, max_bytes: u64, keep: usize) -> Self {
        Self {
            path: path.into(),
            max_bytes,
            keep,
            file: None,
            size: 0,
        }
    }

    /// Appends an entry, rotating first when it would not fit.
    pub fn append(&mut self, entry: &AuditEntry) -> io::Result<()> {
        let mut line = serde_json::to_vec(entry).map_err(io::Error::other)?;
        line.push(b'\n');
        if self.file.is_none() {
            self.open()?;
        }
        if self.size > 0 && self.size + line.len() as u64 > self.max_bytes {
            self.rotate()?;
        }
        let file = match &mut self.file {
            Some(file) => file,
            None => self.file.insert(Self::open_file(&self.path)?),
        };
        file.write_all(&line)?;
        self.size += line.len() as u64;
        Ok(())
    }

    /// Every entry still kept, oldest first, optionally only those of one plugin. Lines that
    /// do not parse (a write cut short by a crash) are skipped.
    pub fn read(&self, plugin: Option<&PluginId>) -> io::Result<Vec<AuditEntry>> {
        let mut entries = Vec::new();
        for index in (0..=self.keep).rev() {
            let path = self.numbered(index);
            let file = match File::open(&path) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            for line in BufReader::new(file).lines() {
                let Ok(entry) = serde_json::from_str::<AuditEntry>(&line?) else {
                    continue;
                };
                if plugin.is_none_or(|plugin| plugin.as_str() == entry.plugin) {
                    entries.push(entry);
                }
            }
        }
        Ok(entries)
    }

    fn open(&mut self) -> io::Result<()> {
        let mut file = Self::open_file(&self.path)?;
        self.size = file.metadata()?.len();
        // A line cut short by a crash is ended, so the next entry starts a line of its own.
        if self.size > 0 && !ends_with_newline(&self.path)? {
            file.write_all(b"\n")?;
            self.size += 1;
        }
        self.file = Some(file);
        Ok(())
    }

    fn open_file(path: &Path) -> io::Result<File> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        OpenOptions::new().create(true).append(true).open(path)
    }

    /// `log` → `log.1` → `log.2` …; the oldest beyond `keep` is removed.
    fn rotate(&mut self) -> io::Result<()> {
        self.file = None;
        if self.keep == 0 {
            fs::remove_file(&self.path)?;
        } else {
            match fs::remove_file(self.numbered(self.keep)) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            for index in (0..self.keep).rev() {
                let from = self.numbered(index);
                if from.exists() {
                    fs::rename(&from, self.numbered(index + 1))?;
                }
            }
        }
        self.size = 0;
        self.file = Some(Self::open_file(&self.path)?);
        Ok(())
    }

    /// The current file for 0, rotated files after.
    fn numbered(&self, index: usize) -> PathBuf {
        if index == 0 {
            return self.path.clone();
        }
        let mut name = self.path.as_os_str().to_owned();
        name.push(format!(".{index}"));
        PathBuf::from(name)
    }
}

fn ends_with_newline(path: &Path) -> io::Result<bool> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = File::open(path)?;
    file.seek(SeekFrom::End(-1))?;
    let mut last = [0];
    file.read_exact(&mut last)?;
    Ok(last[0] == b'\n')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(time: u64, plugin: &str) -> AuditEntry {
        AuditEntry {
            time,
            plugin: plugin.into(),
            capability: "clipboard".into(),
            detail: "write".into(),
            allowed: time.is_multiple_of(2),
            reason: (time % 2 == 1).then(|| "not approved".to_owned()),
        }
    }

    #[test]
    fn appends_and_reads_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("plugin-audit.log");
        let mut log = AuditLog::new(&path);
        for time in 0..4 {
            log.append(&entry(time, if time < 2 { "acme.one" } else { "acme.two" }))
                .expect("append");
        }
        let all = log.read(None).expect("read");
        assert_eq!(
            all.iter().map(|entry| entry.time).collect::<Vec<_>>(),
            [0, 1, 2, 3]
        );
        let one = PluginId::parse("acme.one").expect("id");
        assert_eq!(log.read(Some(&one)).expect("read").len(), 2);
        let first = fs::read_to_string(&path).expect("file");
        assert_eq!(
            first.lines().next(),
            Some(
                r#"{"time":0,"plugin":"acme.one","capability":"clipboard","detail":"write","allowed":true}"#
            )
        );
        // A new log on the same file appends.
        let mut again = AuditLog::new(&path);
        again.append(&entry(4, "acme.one")).expect("append");
        assert_eq!(again.read(None).expect("read").len(), 5);
    }

    #[test]
    fn rotates_by_size_and_keeps_a_few_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("audit.log");
        // Entries of the same length: two-digit times, all allowed.
        let allowed = |time| AuditEntry {
            allowed: true,
            reason: None,
            ..entry(time, "acme.one")
        };
        let line = serde_json::to_vec(&allowed(10)).expect("json").len() as u64 + 1;
        let mut log = AuditLog::with_limits(&path, line * 3, 2);
        for time in 10..40 {
            log.append(&allowed(time)).expect("append");
        }
        let kept: Vec<u64> = log
            .read(None)
            .expect("read")
            .iter()
            .map(|e| e.time)
            .collect();
        // Three files of three entries: the last nine.
        assert_eq!(kept, (31..40).collect::<Vec<_>>());
        assert!(dir.path().join("audit.log.1").exists());
        assert!(dir.path().join("audit.log.2").exists());
        assert!(!dir.path().join("audit.log.3").exists());
        for file in ["audit.log", "audit.log.1", "audit.log.2"] {
            let size = fs::metadata(dir.path().join(file)).expect("meta").len();
            assert!(size <= line * 3, "{file} has {size} bytes");
        }
    }

    #[test]
    fn skips_damaged_lines() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("audit.log");
        let mut log = AuditLog::new(&path);
        log.append(&entry(0, "acme.one")).expect("append");
        drop(log);
        let mut file = OpenOptions::new().append(true).open(&path).expect("open");
        file.write_all(b"{\"time\":1,\"plug").expect("write");
        drop(file);
        let mut log = AuditLog::new(&path);
        log.append(&entry(2, "acme.one")).expect("append");
        let times: Vec<u64> = log
            .read(None)
            .expect("read")
            .iter()
            .map(|e| e.time)
            .collect();
        assert_eq!(times, [0, 2]);
    }
}
