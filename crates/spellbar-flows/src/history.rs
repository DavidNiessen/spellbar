//! The run history: one JSON line per run in `workflow-runs.jsonl` in the data folder, the
//! newest last, at most [`MAX_RUNS`] kept.
//!
//! It is also the audit log of workflows: which trigger started a run, which commands,
//! scripts, files and AI presets its steps used, how long each took and why one failed.
//! Step outputs are never written, only their length, since they may hold copied text.

use std::collections::VecDeque;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use crate::engine::RunRecord;

/// The most runs kept.
pub const MAX_RUNS: usize = 500;

/// The run history file.
#[derive(Debug)]
pub struct History {
    path: PathBuf,
    runs: Mutex<VecDeque<RunRecord>>,
}

impl History {
    /// Opens the history at `path`, reading what is there. Lines that cannot be read are
    /// skipped.
    pub fn open(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let runs = read(&path);
        Self {
            path,
            runs: Mutex::new(runs),
        }
    }

    /// Where it is kept.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Adds a run. When the file has grown past the limit it is written again with only the
    /// newest runs.
    ///
    /// # Errors
    ///
    /// When the file cannot be written; the run is still kept in memory.
    pub fn add(&self, record: &RunRecord) -> std::io::Result<()> {
        let mut runs = self.runs.lock().unwrap_or_else(PoisonError::into_inner);
        runs.push_back(record.clone());
        if runs.len() > MAX_RUNS + MAX_RUNS / 5 {
            while runs.len() > MAX_RUNS {
                runs.pop_front();
            }
            return rewrite(&self.path, &runs);
        }
        drop(runs);
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        let mut line = serde_json::to_string(record).map_err(std::io::Error::other)?;
        line.push('\n');
        file.write_all(line.as_bytes())
    }

    /// The newest runs first, of one workflow or all, at most `limit`.
    pub fn runs(&self, workflow: Option<&str>, limit: usize) -> Vec<RunRecord> {
        self.runs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .rev()
            .filter(|run| workflow.is_none_or(|id| run.workflow == id))
            .take(limit)
            .cloned()
            .collect()
    }

    /// How many runs are kept.
    pub fn len(&self) -> usize {
        self.runs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// Whether no run is kept.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Forgets every run, or those of one workflow.
    ///
    /// # Errors
    ///
    /// When the file cannot be written.
    pub fn clear(&self, workflow: Option<&str>) -> std::io::Result<()> {
        let mut runs = self.runs.lock().unwrap_or_else(PoisonError::into_inner);
        match workflow {
            Some(id) => runs.retain(|run| run.workflow != id),
            None => runs.clear(),
        }
        if runs.is_empty() {
            return match std::fs::remove_file(&self.path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        }
        rewrite(&self.path, &runs)
    }
}

fn read(path: &Path) -> VecDeque<RunRecord> {
    let Ok(file) = std::fs::File::open(path) else {
        return VecDeque::new();
    };
    let mut runs: VecDeque<RunRecord> = BufReader::new(file)
        .lines()
        .map_while(Result::ok)
        .filter_map(|line| serde_json::from_str(&line).ok())
        .collect();
    while runs.len() > MAX_RUNS {
        runs.pop_front();
    }
    runs
}

fn rewrite(path: &Path, runs: &VecDeque<RunRecord>) -> std::io::Result<()> {
    let mut text = String::new();
    for run in runs {
        text.push_str(&serde_json::to_string(run).map_err(std::io::Error::other)?);
        text.push('\n');
    }
    spellbar_config::UserFile::new(path).write(&text)
}
