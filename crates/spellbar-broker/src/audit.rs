//! The audit log behind the privacy dashboard (EXT-11): one JSON line per privileged request,
//! in `plugin-audit.log` in the data folder, rotated by size.
//!
//! Entries name what was reached (a host, a path, a program, "write" for the clipboard) and,
//! for web requests, the method, status and size of the answer; never contents. The log is
//! append-only: entries are never edited, and old ones leave only by rotation, which keeps
//! the current file and [`AuditLog::KEEP`] older ones of at most [`AuditLog::MAX_BYTES`]
//! each (`plugin-audit.log.1` is the newest of those).
//!
//! The dashboard reads the newest entries first: [`AuditLog::query`] reads the files from
//! their end, newest file first, and stops as soon as it has enough entries or reaches ones
//! older than asked for, so a page costs a few kilobytes however long the log is. When each
//! plugin last used each capability comes from an index built by one pass over the files the
//! first time it is asked for and kept current by every append.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead as _, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use spellbar_plugin::PluginId;

/// One decision.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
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
    /// A web request's method: `GET`, `POST`, ...
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// The status a web request was answered with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    /// The size of a web request's answer, in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// Why an allowed request could not be carried out, such as a web request that found no
    /// server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Which entries [`AuditLog::query`] returns.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuditFilter {
    /// Only this plugin's.
    pub plugin: Option<String>,
    /// Only this capability's, by key.
    pub capability: Option<String>,
    /// Only entries at or after this time (milliseconds since the Unix epoch).
    pub since: Option<u64>,
    /// Only entries before this time, for the next page of a long list.
    pub before: Option<u64>,
}

impl AuditFilter {
    fn accepts(&self, entry: &AuditEntry) -> bool {
        self.plugin
            .as_ref()
            .is_none_or(|plugin| *plugin == entry.plugin)
            && self
                .capability
                .as_ref()
                .is_none_or(|capability| *capability == entry.capability)
            && self.since.is_none_or(|since| entry.time >= since)
            && self.before.is_none_or(|before| entry.time < before)
    }
}

/// When a plugin last used a capability, and whether it was allowed then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LastUse {
    /// When it was last asked for, allowed or not.
    pub time: u64,
    /// When it was last allowed, if it ever was since the oldest entry kept.
    pub allowed: Option<u64>,
}

/// Last uses by plugin and capability key.
pub type LastUses = BTreeMap<(String, String), LastUse>;

/// The log file and its rotated predecessors.
#[derive(Debug)]
pub struct AuditLog {
    path: PathBuf,
    max_bytes: u64,
    keep: usize,
    file: Option<File>,
    size: u64,
    /// Built on first use, then kept current by [`append`](Self::append).
    last_uses: Option<LastUses>,
}

/// How much of a file is read at a time from its end.
const CHUNK: usize = 64 * 1024;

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
            last_uses: None,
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
        if let Some(uses) = &mut self.last_uses {
            note_use(uses, entry);
        }
        Ok(())
    }

    /// Every entry still kept, oldest first, optionally only those of one plugin. Lines that
    /// do not parse (a write cut short by a crash) are skipped.
    pub fn read(&self, plugin: Option<&PluginId>) -> io::Result<Vec<AuditEntry>> {
        let mut entries = Vec::new();
        self.for_each(|entry| {
            if plugin.is_none_or(|plugin| plugin.as_str() == entry.plugin) {
                entries.push(entry);
            }
        })?;
        Ok(entries)
    }

    /// At most `limit` entries that `filter` accepts, newest first. Reads the files from
    /// their end and stops early, so recent pages are cheap however long the log is.
    pub fn query(&self, filter: &AuditFilter, limit: usize) -> io::Result<Vec<AuditEntry>> {
        let mut found = Vec::new();
        if limit == 0 {
            return Ok(found);
        }
        for index in 0..=self.keep {
            let Some(file) = open_existing(&self.numbered(index))? else {
                continue;
            };
            let mut older_than_wanted = false;
            for_each_line_backwards(file, CHUNK, |line| {
                let Ok(entry) = serde_json::from_slice::<AuditEntry>(line) else {
                    return true;
                };
                // Entries are appended in time order, so the rest are older still.
                if filter.since.is_some_and(|since| entry.time < since) {
                    older_than_wanted = true;
                    return false;
                }
                if filter.accepts(&entry) {
                    found.push(entry);
                }
                found.len() < limit
            })?;
            if older_than_wanted || found.len() >= limit {
                break;
            }
        }
        Ok(found)
    }

    /// When each plugin last used each capability.
    pub fn last_uses(&mut self) -> io::Result<&LastUses> {
        if self.last_uses.is_none() {
            let mut uses = LastUses::new();
            self.for_each(|entry| note_use(&mut uses, &entry))?;
            self.last_uses = Some(uses);
        }
        Ok(self.last_uses.get_or_insert_default())
    }

    /// Writes the entries `filter` accepts as a JSON array, oldest first, for an export.
    /// Returns how many there were.
    pub fn export(&self, filter: &AuditFilter, out: &mut impl Write) -> io::Result<usize> {
        let mut count = 0;
        let mut result = Ok(());
        out.write_all(b"[")?;
        self.for_each(|entry| {
            if result.is_err() || !filter.accepts(&entry) {
                return;
            }
            result = (|| {
                out.write_all(if count == 0 { b"\n  " } else { b",\n  " })?;
                serde_json::to_writer(&mut *out, &entry).map_err(io::Error::other)
            })();
            count += 1;
        })?;
        result?;
        out.write_all(if count == 0 { b"]\n" } else { b"\n]\n" })?;
        Ok(count)
    }

    /// The size of the log and its rotated files, in bytes.
    pub fn size(&self) -> u64 {
        (0..=self.keep)
            .filter_map(|index| fs::metadata(self.numbered(index)).ok())
            .map(|meta| meta.len())
            .sum()
    }

    /// Calls `visit` with every entry, oldest first.
    fn for_each(&self, mut visit: impl FnMut(AuditEntry)) -> io::Result<()> {
        for index in (0..=self.keep).rev() {
            let Some(file) = open_existing(&self.numbered(index))? else {
                continue;
            };
            for line in BufReader::new(file).split(b'\n') {
                if let Ok(entry) = serde_json::from_slice::<AuditEntry>(&line?) {
                    visit(entry);
                }
            }
        }
        Ok(())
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

fn note_use(uses: &mut LastUses, entry: &AuditEntry) {
    let last = uses
        .entry((entry.plugin.clone(), entry.capability.clone()))
        .or_insert(LastUse {
            time: entry.time,
            allowed: None,
        });
    last.time = last.time.max(entry.time);
    if entry.allowed {
        last.allowed = Some(last.allowed.map_or(entry.time, |time| time.max(entry.time)));
    }
}

fn open_existing(path: &Path) -> io::Result<Option<File>> {
    match File::open(path) {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Calls `visit` with the lines of `file` from the last to the first (without their line
/// ends, empty ones left out) until it answers `false`. Reads `chunk_size` bytes at a time
/// from the end.
fn for_each_line_backwards(
    mut file: File,
    chunk_size: usize,
    mut visit: impl FnMut(&[u8]) -> bool,
) -> io::Result<()> {
    let mut end = file.seek(SeekFrom::End(0))?;
    // The start of the file read so far: its first line may continue in the part before.
    let mut tail: Vec<u8> = Vec::new();
    let mut chunk = vec![0; chunk_size];
    while end > 0 {
        let start = end.saturating_sub(chunk_size as u64);
        let length = usize::try_from(end - start).unwrap_or(chunk_size);
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut chunk[..length])?;
        let mut buffer = chunk[..length].to_vec();
        buffer.extend_from_slice(&tail);
        end = start;
        let whole = if start == 0 {
            tail = Vec::new();
            &buffer[..]
        } else {
            match buffer.iter().position(|byte| *byte == b'\n') {
                // One line longer than what was read: read on.
                None => {
                    tail = buffer;
                    continue;
                }
                Some(at) => {
                    tail = buffer[..at].to_vec();
                    &buffer[at + 1..]
                }
            }
        };
        for line in whole.rsplit(|byte| *byte == b'\n') {
            if !line.is_empty() && !visit(line) {
                return Ok(());
            }
        }
    }
    Ok(())
}

fn ends_with_newline(path: &Path) -> io::Result<bool> {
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
            ..AuditEntry::default()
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
    fn network(time: u64, plugin: &str) -> AuditEntry {
        AuditEntry {
            time,
            plugin: plugin.into(),
            capability: "network".into(),
            detail: "api.example.com".into(),
            allowed: true,
            method: Some("GET".into()),
            status: Some(200),
            bytes: Some(512),
            ..AuditEntry::default()
        }
    }

    #[test]
    fn queries_read_the_newest_entries_first_across_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("audit.log");
        let line = serde_json::to_vec(&network(10, "acme.one"))
            .expect("json")
            .len() as u64
            + 1;
        // Four entries per file, three files kept.
        let mut log = AuditLog::with_limits(&path, line * 4 + 8, 2);
        for time in 10..22 {
            let plugin = if time % 3 == 0 {
                "acme.two"
            } else {
                "acme.one"
            };
            let mut entry = network(time, plugin);
            if time % 4 == 0 {
                entry.capability = "clipboard".into();
            }
            log.append(&entry).expect("append");
        }
        let times = |entries: Vec<AuditEntry>| entries.iter().map(|e| e.time).collect::<Vec<_>>();
        let all = AuditFilter::default();
        assert_eq!(
            times(log.query(&all, 5).expect("query")),
            [21, 20, 19, 18, 17]
        );
        // The next page starts before the last entry shown.
        let next = AuditFilter {
            before: Some(17),
            ..AuditFilter::default()
        };
        assert_eq!(times(log.query(&next, 3).expect("query")), [16, 15, 14]);
        let two = AuditFilter {
            plugin: Some("acme.two".into()),
            ..AuditFilter::default()
        };
        assert_eq!(times(log.query(&two, 10).expect("query")), [21, 18, 15, 12]);
        let clipboard = AuditFilter {
            capability: Some("clipboard".into()),
            since: Some(13),
            ..AuditFilter::default()
        };
        assert_eq!(times(log.query(&clipboard, 10).expect("query")), [20, 16]);
        // Network details survive the round trip.
        let newest = log.query(&all, 1).expect("query").remove(0);
        assert_eq!(newest, network(21, "acme.two"));
    }

    #[test]
    fn lines_longer_than_a_chunk_are_read_whole() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("lines");
        fs::write(&path, "alpha\n\nbravo-bravo-bravo\ncharlie\nd").expect("write");
        for chunk in [1, 2, 3, 7, 64] {
            let mut lines = Vec::new();
            for_each_line_backwards(File::open(&path).expect("open"), chunk, |line| {
                lines.push(String::from_utf8(line.to_vec()).expect("utf-8"));
                true
            })
            .expect("read");
            assert_eq!(
                lines,
                ["d", "charlie", "bravo-bravo-bravo", "alpha"],
                "chunk {chunk}"
            );
        }
        let mut first = Vec::new();
        for_each_line_backwards(File::open(&path).expect("open"), 4, |line| {
            first.push(line.to_vec());
            false
        })
        .expect("read");
        assert_eq!(first, [b"d".to_vec()]);
    }

    #[test]
    fn last_uses_are_indexed_and_kept_current() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("audit.log");
        let mut log = AuditLog::new(&path);
        log.append(&entry(2, "acme.one")).expect("append");
        log.append(&entry(3, "acme.one")).expect("append");
        let mut log = AuditLog::new(&path);
        let key = ("acme.one".to_owned(), "clipboard".to_owned());
        assert_eq!(
            log.last_uses().expect("index").get(&key),
            Some(&LastUse {
                time: 3,
                allowed: Some(2)
            })
        );
        log.append(&network(9, "acme.one")).expect("append");
        let uses = log.last_uses().expect("index");
        assert_eq!(uses.len(), 2);
        assert_eq!(
            uses.get(&("acme.one".to_owned(), "network".to_owned())),
            Some(&LastUse {
                time: 9,
                allowed: Some(9)
            })
        );
    }

    #[test]
    fn exports_json() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut log = AuditLog::new(dir.path().join("audit.log"));
        let mut empty = Vec::new();
        assert_eq!(
            log.export(&AuditFilter::default(), &mut empty)
                .expect("export"),
            0
        );
        assert_eq!(String::from_utf8(empty).expect("utf-8"), "[]\n");
        log.append(&entry(1, "acme.one")).expect("append");
        log.append(&network(2, "acme.two")).expect("append");
        let mut out = Vec::new();
        let filter = AuditFilter {
            plugin: Some("acme.two".into()),
            ..AuditFilter::default()
        };
        assert_eq!(log.export(&filter, &mut out).expect("export"), 1);
        let parsed: Vec<AuditEntry> = serde_json::from_slice(&out).expect("json");
        assert_eq!(parsed, [network(2, "acme.two")]);
        assert!(log.size() > 0);
    }
}
