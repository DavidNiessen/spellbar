//! Models on disk (AI-1): downloading them from the manifest's URLs with resume, progress and
//! checksums, finding them for the sidecar, and deleting them.
//!
//! Each model has a folder named after its ID in the models folder. A file is downloaded to
//! `<name>.part`, which survives a cancelled or broken download and is continued with an
//! HTTP range request next time; it is hashed while it is written (a continued download
//! hashes what is there first) and renamed to its name only when its size and SHA-256 match
//! the manifest. When every file is in place, `installed.json` records the checksums: a
//! model counts as installed only while that record matches the manifest, so a manifest
//! that publishes new files for a model shows it as having an update.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::manifest::{ModelEntry, ModelFile};

/// Space left free on the disk beyond the download itself.
pub const DISK_MARGIN: u64 = 512 * 1024 * 1024;

const RECORD: &str = "installed.json";
const CHUNK: usize = 256 * 1024;

/// Where a model stands on this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum ModelStatus {
    /// Nothing downloaded.
    NotInstalled,
    /// Part of it is downloaded; a download continues from there.
    Partial {
        /// Bytes on disk.
        #[cfg_attr(feature = "specta", specta(type = f64))]
        downloaded: u64,
    },
    /// Downloaded and checked.
    Installed,
    /// An older version is installed; the manifest has new files.
    UpdateAvailable,
}

/// How far a download is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Progress {
    /// Bytes of the model on disk.
    #[cfg_attr(feature = "specta", specta(type = f64))]
    pub downloaded: u64,
    /// Bytes of the whole model.
    #[cfg_attr(feature = "specta", specta(type = f64))]
    pub total: u64,
    /// True while the finished files are checked.
    pub verifying: bool,
}

/// Why a download stopped.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DownloadError {
    /// The user cancelled; what was downloaded is kept for next time.
    #[error("The download was cancelled")]
    Cancelled,
    /// Not enough room on the disk.
    #[error(
        "Not enough disk space: the model needs {needed} more, and {available} are free",
        needed = format_bytes(*.needed),
        available = format_bytes(*.available)
    )]
    DiskFull {
        /// Bytes still to download, with a margin.
        needed: u64,
        /// Bytes free.
        available: u64,
    },
    /// A file did not match its checksum; it was deleted.
    #[error("{0} did not match its checksum and was deleted. Try again.")]
    Checksum(String),
    /// The network or the server failed.
    #[error("{0}")]
    Network(String),
    /// Reading or writing the disk failed.
    #[error("{0}")]
    Io(String),
}

impl From<io::Error> for DownloadError {
    fn from(error: io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

/// `1.3 GB`, for messages.
pub fn format_bytes(bytes: u64) -> String {
    #[expect(clippy::cast_precision_loss, reason = "for display")]
    let value = bytes as f64;
    if value >= 1e9 {
        format!("{:.1} GB", value / 1e9)
    } else if value >= 1e6 {
        format!("{:.0} MB", value / 1e6)
    } else {
        format!("{:.0} KB", (value / 1e3).ceil())
    }
}

/// An open download of one file.
pub struct Body {
    /// The bytes from the requested offset on (or from the start, see `resumed`).
    pub reader: Box<dyn Read + Send>,
    /// Whether the source continues at the requested offset; when `false` it starts over.
    pub resumed: bool,
}

impl std::fmt::Debug for Body {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Body")
            .field("resumed", &self.resumed)
            .finish_non_exhaustive()
    }
}

/// Where model files come from.
pub trait Source: Send + Sync {
    /// Opens `url` from byte `offset` on.
    ///
    /// # Errors
    ///
    /// A message for the user.
    fn open(&self, url: &str, offset: u64) -> Result<Body, String>;

    /// Reads a small document, such as the manifest.
    ///
    /// # Errors
    ///
    /// A message for the user.
    fn fetch_text(&self, url: &str, max: u64) -> Result<String, String> {
        let mut text = String::new();
        self.open(url, 0)?
            .reader
            .take(max)
            .read_to_string(&mut text)
            .map_err(|error| format!("{url}: {error}"))?;
        Ok(text)
    }
}

/// HTTPS downloads with `ureq` (which follows `HTTPS_PROXY`), and absolute paths or
/// `file://` URLs read from disk, for development manifests and tests.
#[derive(Debug)]
pub struct HttpSource {
    agent: ureq::Agent,
}

impl HttpSource {
    /// A source with the app's TLS setup and a user agent naming the app.
    #[expect(
        deprecated,
        reason = "ring is the TLS provider the app ships; it lacks only post-quantum key exchange"
    )]
    pub fn new(user_agent: &str) -> Self {
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::Rustls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .build();
        let agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .https_only(true)
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_body(Some(Duration::from_mins(1)))
            .user_agent(user_agent)
            .build()
            .new_agent();
        Self { agent }
    }
}

/// The path of a local `url`: `file://…` or an absolute path.
fn local_path(url: &str) -> Option<PathBuf> {
    if let Some(path) = url.strip_prefix("file://") {
        return Some(PathBuf::from(path));
    }
    let path = Path::new(url);
    path.is_absolute().then(|| path.to_owned())
}

impl Source for HttpSource {
    fn open(&self, url: &str, offset: u64) -> Result<Body, String> {
        if let Some(path) = local_path(url) {
            let mut file = File::open(&path).map_err(|error| format!("{url}: {error}"))?;
            file.seek(SeekFrom::Start(offset))
                .map_err(|error| format!("{url}: {error}"))?;
            return Ok(Body {
                reader: Box::new(file),
                resumed: true,
            });
        }
        if !url.starts_with("https://") {
            return Err(format!("{url}: only https:// URLs are downloaded"));
        }
        let mut request = self.agent.get(url);
        if offset > 0 {
            request = request.header("Range", &format!("bytes={offset}-"));
        }
        let response = request.call().map_err(|error| match error {
            ureq::Error::StatusCode(404) => {
                "The model is not published yet (the release has no such file)".to_owned()
            }
            ureq::Error::StatusCode(416) => {
                "The download cannot be continued; delete the model and try again".to_owned()
            }
            other => format!("Download failed: {other}"),
        })?;
        let resumed = offset > 0 && response.status() == 206;
        Ok(Body {
            reader: Box::new(response.into_body().into_reader()),
            resumed,
        })
    }
}

/// What `installed.json` records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    id: String,
    files: Vec<RecordedFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedFile {
    name: String,
    sha256: String,
}

/// The models folder.
#[derive(Debug, Clone)]
pub struct ModelStore {
    dir: PathBuf,
}

impl ModelStore {
    /// The models in `dir` (created when needed).
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// The models folder.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn model_dir(&self, id: &str) -> PathBuf {
        self.dir.join(id)
    }

    /// The file the sidecar loads for `model`.
    pub fn path(&self, model: &ModelEntry) -> Option<PathBuf> {
        model
            .files
            .first()
            .map(|file| self.model_dir(&model.id).join(&file.name))
    }

    fn record(&self, id: &str) -> Option<Record> {
        let text = fs::read_to_string(self.model_dir(id).join(RECORD)).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// Where `model` stands.
    pub fn status(&self, model: &ModelEntry) -> ModelStatus {
        if let Some(record) = self.record(&model.id) {
            let current = record.files.len() == model.files.len()
                && record
                    .files
                    .iter()
                    .zip(&model.files)
                    .all(|(recorded, file)| {
                        recorded.name == file.name && recorded.sha256 == file.sha256
                    });
            let present = record
                .files
                .iter()
                .all(|file| self.model_dir(&model.id).join(&file.name).is_file());
            if present {
                return if current {
                    ModelStatus::Installed
                } else {
                    ModelStatus::UpdateAvailable
                };
            }
        }
        let downloaded = self.on_disk(model);
        if downloaded > 0 {
            ModelStatus::Partial { downloaded }
        } else {
            ModelStatus::NotInstalled
        }
    }

    /// Bytes of `model`'s current files on disk, finished or partial.
    fn on_disk(&self, model: &ModelEntry) -> u64 {
        let dir = self.model_dir(&model.id);
        model
            .files
            .iter()
            .map(|file| {
                let done = dir.join(&file.name);
                let part = dir.join(part_name(file));
                fs::metadata(&done)
                    .or_else(|_| fs::metadata(&part))
                    .map_or(0, |meta| meta.len())
            })
            .sum()
    }

    /// Bytes the folder of model `id` takes.
    pub fn disk_usage(&self, id: &str) -> u64 {
        fs::read_dir(self.model_dir(id)).map_or(0, |entries| {
            entries
                .flatten()
                .filter_map(|entry| entry.metadata().ok())
                .filter(fs::Metadata::is_file)
                .map(|meta| meta.len())
                .sum()
        })
    }

    /// Deletes model `id`, finished and partial files alike.
    ///
    /// # Errors
    ///
    /// When the folder cannot be removed.
    pub fn delete(&self, id: &str) -> io::Result<()> {
        if id.is_empty() || id.contains(['/', '\\', '.']) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a model ID",
            ));
        }
        match fs::remove_dir_all(self.model_dir(id)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }

    /// The IDs of folders in the models folder, for cleaning up models the manifest no
    /// longer lists.
    pub fn folders(&self) -> Vec<String> {
        let mut ids: Vec<String> = fs::read_dir(&self.dir)
            .map(|entries| {
                entries
                    .flatten()
                    .filter(|entry| entry.path().is_dir())
                    .filter_map(|entry| entry.file_name().into_string().ok())
                    .collect()
            })
            .unwrap_or_default();
        ids.sort();
        ids
    }

    /// Downloads `model`'s missing files from `source`, continuing partial ones, and checks
    /// them. `free_space` answers the bytes free on the disk of a folder (`None` when it
    /// cannot tell); `progress` is called after every chunk; `cancel` is checked between
    /// chunks.
    ///
    /// # Errors
    ///
    /// Why it stopped; partial files stay for the next try, except a file that failed its
    /// checksum.
    pub fn download(
        &self,
        model: &ModelEntry,
        source: &dyn Source,
        free_space: &dyn Fn(&Path) -> Option<u64>,
        progress: &mut dyn FnMut(Progress),
        cancel: &AtomicBool,
    ) -> Result<(), DownloadError> {
        let dir = self.model_dir(&model.id);
        fs::create_dir_all(&dir)?;
        let total = model.size();
        let have = self.on_disk(model);
        let missing = total.saturating_sub(have);
        if missing > 0
            && let Some(available) = free_space(&dir)
            && available < missing + DISK_MARGIN
        {
            return Err(DownloadError::DiskFull {
                needed: missing + DISK_MARGIN,
                available,
            });
        }
        // A model whose files changed: start from the new files.
        if self.record(&model.id).is_some() {
            fs::remove_file(dir.join(RECORD))?;
        }
        let mut done_before = 0;
        for file in &model.files {
            let target = dir.join(&file.name);
            if target.is_file() && fs::metadata(&target)?.len() == file.size {
                // Finished earlier in an interrupted run: check it once more.
                progress(Progress {
                    downloaded: done_before + file.size,
                    total,
                    verifying: true,
                });
                if sha256_file(&target, cancel)? == file.sha256 {
                    done_before += file.size;
                    continue;
                }
                fs::remove_file(&target)?;
            }
            download_file(&dir, file, source, cancel, &mut |downloaded| {
                progress(Progress {
                    downloaded: done_before + downloaded,
                    total,
                    verifying: false,
                });
            })?;
            done_before += file.size;
        }
        let record = Record {
            id: model.id.clone(),
            files: model
                .files
                .iter()
                .map(|file| RecordedFile {
                    name: file.name.clone(),
                    sha256: file.sha256.clone(),
                })
                .collect(),
        };
        let json = serde_json::to_vec_pretty(&record).map_err(io::Error::other)?;
        fs::write(dir.join(RECORD), json)?;
        // Files of an older version of the model go.
        for entry in fs::read_dir(&dir)?.flatten() {
            let name = entry.file_name();
            let keep = name == RECORD || model.files.iter().any(|file| *file.name == *name);
            if !keep && entry.path().is_file() {
                let _ = fs::remove_file(entry.path());
            }
        }
        Ok(())
    }
}

fn part_name(file: &ModelFile) -> String {
    format!("{}.part", file.name)
}

/// Downloads one file to `<name>.part`, continuing it, and renames it when it checks out.
fn download_file(
    dir: &Path,
    file: &ModelFile,
    source: &dyn Source,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<(), DownloadError> {
    let part = dir.join(part_name(file));
    let mut hasher = Sha256::new();
    let mut offset = fs::metadata(&part).map_or(0, |meta| meta.len());
    if offset > file.size {
        offset = 0;
    }
    let mut output = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&part)?;
    if offset > 0 {
        // Hash what is there, so the whole file is checked at the end.
        let mut existing = (&output).take(offset);
        let mut buffer = vec![0; CHUNK];
        loop {
            let read = existing.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
    }
    let mut body = if offset < file.size {
        Some(
            source
                .open(&file.url, offset)
                .map_err(DownloadError::Network)?,
        )
    } else {
        None
    };
    if let Some(opened) = &body
        && !opened.resumed
        && offset > 0
    {
        // The server starts over: so do we.
        offset = 0;
        hasher = Sha256::new();
    }
    output.set_len(offset)?;
    output.seek(SeekFrom::Start(offset))?;
    progress(offset);
    if let Some(body) = &mut body {
        let mut buffer = vec![0; CHUNK];
        let mut written = offset;
        loop {
            if cancel.load(Ordering::Relaxed) {
                output.flush()?;
                return Err(DownloadError::Cancelled);
            }
            let read = body
                .reader
                .read(&mut buffer)
                .map_err(|error| DownloadError::Network(format!("Download failed: {error}")))?;
            if read == 0 {
                break;
            }
            let room = file.size.saturating_sub(written);
            let take = usize::try_from(room).map_or(read, |room| read.min(room));
            output.write_all(&buffer[..take])?;
            hasher.update(&buffer[..take]);
            written += take as u64;
            progress(written);
            if take < read {
                break;
            }
        }
        if written < file.size {
            output.flush()?;
            return Err(DownloadError::Network(format!(
                "The download of {} ended early; it continues from there next time",
                file.name
            )));
        }
    }
    output.sync_all()?;
    drop(output);
    let digest = hex(&hasher.finalize());
    if digest != file.sha256 {
        let _ = fs::remove_file(&part);
        return Err(DownloadError::Checksum(file.name.clone()));
    }
    fs::rename(&part, dir.join(&file.name))?;
    Ok(())
}

/// Lower-case hex SHA-256 of a file.
///
/// # Errors
///
/// When reading fails or `cancel` is set.
pub fn sha256_file(path: &Path, cancel: &AtomicBool) -> Result<String, DownloadError> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; CHUNK];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(DownloadError::Cancelled);
        }
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use super::*;
    use crate::manifest::Capability;

    /// Serves files from memory, optionally failing after some bytes or ignoring ranges.
    #[derive(Default)]
    struct Memory {
        files: HashMap<String, Vec<u8>>,
        fail_after: Mutex<Option<usize>>,
        no_ranges: bool,
        opened: Mutex<Vec<(String, u64)>>,
    }

    struct Failing {
        data: io::Cursor<Vec<u8>>,
        left: usize,
    }

    impl Read for Failing {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.left == 0 {
                return Err(io::Error::new(io::ErrorKind::ConnectionReset, "reset"));
            }
            let len = buf.len().min(self.left);
            let read = self.data.read(&mut buf[..len])?;
            self.left -= read;
            Ok(read)
        }
    }

    impl Source for Memory {
        fn open(&self, url: &str, offset: u64) -> Result<Body, String> {
            self.opened
                .lock()
                .expect("lock")
                .push((url.to_owned(), offset));
            let data = self.files.get(url).ok_or("404")?.clone();
            let start = if self.no_ranges { 0 } else { offset };
            let rest = data[usize::try_from(start).expect("small")..].to_vec();
            let resumed = !self.no_ranges;
            match self.fail_after.lock().expect("lock").take() {
                Some(left) => Ok(Body {
                    reader: Box::new(Failing {
                        data: io::Cursor::new(rest),
                        left,
                    }),
                    resumed,
                }),
                None => Ok(Body {
                    reader: Box::new(io::Cursor::new(rest)),
                    resumed,
                }),
            }
        }
    }

    fn sha(data: &[u8]) -> String {
        hex(&Sha256::digest(data))
    }

    fn entry(files: &[(&str, &[u8])]) -> ModelEntry {
        ModelEntry {
            id: "chat-test".into(),
            title: "Test".into(),
            family: "Test".into(),
            description: String::new(),
            license: "MIT".into(),
            license_url: "https://example.com".into(),
            quantization: "Q4".into(),
            context_length: 4096,
            min_ram_gb: 1,
            capabilities: vec![Capability::Chat],
            files: files
                .iter()
                .map(|(name, data)| ModelFile {
                    name: (*name).into(),
                    size: data.len() as u64,
                    sha256: sha(data),
                    url: format!("mem://{name}"),
                })
                .collect(),
        }
    }

    fn data(len: usize, seed: u8) -> Vec<u8> {
        (0..len)
            .map(|i| u8::try_from(i % 251).expect("small") ^ seed)
            .collect()
    }

    fn source(model: &ModelEntry, contents: &[Vec<u8>]) -> Memory {
        Memory {
            files: model
                .files
                .iter()
                .zip(contents)
                .map(|(file, data)| (file.url.clone(), data.clone()))
                .collect(),
            ..Memory::default()
        }
    }

    #[test]
    fn downloads_checks_and_records_a_split_model() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = ModelStore::new(dir.path());
        let (a, b) = (data(700_000, 1), data(300_000, 2));
        let model = entry(&[("m-00001-of-00002.gguf", &a), ("m-00002-of-00002.gguf", &b)]);
        assert_eq!(store.status(&model), ModelStatus::NotInstalled);
        let mut last = None;
        store
            .download(
                &model,
                &source(&model, &[a, b]),
                &|_| None,
                &mut |p| last = Some(p),
                &AtomicBool::new(false),
            )
            .expect("downloaded");
        assert_eq!(store.status(&model), ModelStatus::Installed);
        assert_eq!(last.map(|p| p.downloaded), Some(1_000_000));
        assert_eq!(
            store.path(&model),
            Some(dir.path().join("chat-test/m-00001-of-00002.gguf"))
        );
        assert!(store.disk_usage("chat-test") >= 1_000_000);
        store.delete("chat-test").expect("deleted");
        assert_eq!(store.status(&model), ModelStatus::NotInstalled);
        assert!(store.delete("../x").is_err());
    }

    #[test]
    fn a_broken_download_continues_where_it_stopped() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = ModelStore::new(dir.path());
        let content = data(1_000_000, 3);
        let model = entry(&[("m.gguf", &content)]);
        let memory = source(&model, std::slice::from_ref(&content));
        *memory.fail_after.lock().expect("lock") = Some(400_000);
        let error = store
            .download(
                &model,
                &memory,
                &|_| None,
                &mut |_| {},
                &AtomicBool::new(false),
            )
            .expect_err("broken");
        assert!(matches!(error, DownloadError::Network(_)), "{error}");
        assert_eq!(
            store.status(&model),
            ModelStatus::Partial {
                downloaded: 400_000
            }
        );
        store
            .download(
                &model,
                &memory,
                &|_| None,
                &mut |_| {},
                &AtomicBool::new(false),
            )
            .expect("continued");
        assert_eq!(store.status(&model), ModelStatus::Installed);
        let opened = memory.opened.lock().expect("lock").clone();
        assert_eq!(opened[1], ("mem://m.gguf".to_owned(), 400_000));
    }

    #[test]
    fn a_server_without_ranges_starts_over() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = ModelStore::new(dir.path());
        let content = data(500_000, 4);
        let model = entry(&[("m.gguf", &content)]);
        fs::create_dir_all(dir.path().join("chat-test")).expect("dir");
        fs::write(dir.path().join("chat-test/m.gguf.part"), b"garbage").expect("part");
        let mut memory = source(&model, &[content]);
        memory.no_ranges = true;
        store
            .download(
                &model,
                &memory,
                &|_| None,
                &mut |_| {},
                &AtomicBool::new(false),
            )
            .expect("downloaded");
        assert_eq!(store.status(&model), ModelStatus::Installed);
    }

    #[test]
    fn a_wrong_checksum_deletes_the_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = ModelStore::new(dir.path());
        let content = data(10_000, 5);
        let mut model = entry(&[("m.gguf", &content)]);
        model.files[0].sha256 = "00".repeat(32);
        let error = store
            .download(
                &model,
                &source(&model, &[content]),
                &|_| None,
                &mut |_| {},
                &AtomicBool::new(false),
            )
            .expect_err("mismatch");
        assert_eq!(error, DownloadError::Checksum("m.gguf".into()));
        assert_eq!(store.status(&model), ModelStatus::NotInstalled);
    }

    #[test]
    fn checks_disk_space_and_stops_when_cancelled() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = ModelStore::new(dir.path());
        let content = data(10_000, 6);
        let model = entry(&[("m.gguf", &content)]);
        let memory = source(&model, &[content]);
        let error = store
            .download(
                &model,
                &memory,
                &|_| Some(1000),
                &mut |_| {},
                &AtomicBool::new(false),
            )
            .expect_err("full");
        assert!(matches!(error, DownloadError::DiskFull { .. }));
        assert!(error.to_string().contains("disk space"), "{error}");
        let error = store
            .download(
                &model,
                &memory,
                &|_| None,
                &mut |_| {},
                &AtomicBool::new(true),
            )
            .expect_err("cancelled");
        assert_eq!(error, DownloadError::Cancelled);
    }

    #[test]
    fn new_files_in_the_manifest_mean_an_update() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = ModelStore::new(dir.path());
        let old = data(1000, 7);
        let model = entry(&[("old.gguf", &old)]);
        store
            .download(
                &model,
                &source(&model, std::slice::from_ref(&old)),
                &|_| None,
                &mut |_| {},
                &AtomicBool::new(false),
            )
            .expect("downloaded");
        let new = data(1200, 8);
        let updated = entry(&[("new.gguf", &new)]);
        assert_eq!(store.status(&updated), ModelStatus::UpdateAvailable);
        store
            .download(
                &updated,
                &source(&updated, &[new]),
                &|_| None,
                &mut |_| {},
                &AtomicBool::new(false),
            )
            .expect("updated");
        assert_eq!(store.status(&updated), ModelStatus::Installed);
        assert!(!dir.path().join("chat-test/old.gguf").exists());
    }

    #[test]
    fn local_files_are_read_from_an_offset() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("f.gguf");
        fs::write(&path, b"0123456789").expect("written");
        let source = HttpSource::new("test");
        let mut body = source
            .open(&format!("file://{}", path.display()), 4)
            .expect("opened");
        let mut text = String::new();
        body.reader.read_to_string(&mut text).expect("read");
        assert_eq!(text, "456789");
        assert!(source.open("http://example.com/x", 0).is_err());
    }

    #[test]
    fn bytes_read_well() {
        assert_eq!(format_bytes(1_280_835_840), "1.3 GB");
        assert_eq!(format_bytes(532_517_120), "533 MB");
        assert_eq!(format_bytes(1500), "2 KB");
    }
}
