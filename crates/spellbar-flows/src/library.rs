//! The workflows folder: one `<id>.toml` file per workflow, read when it changes.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use spellbar_config::{FileWatch, UserFile};

use crate::compile::{self, Plan, Problem, Severity};
use crate::spec::{self, StepSpec, StepType, TriggerSpec, WorkflowSpec};

/// The largest workflow file read.
const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// The most workflows read.
const MAX_WORKFLOWS: usize = 1000;

/// One workflow file, read and checked.
#[derive(Debug, Clone)]
pub struct Workflow {
    /// Its ID: the file name without `.toml`.
    pub id: String,
    /// The file.
    pub path: PathBuf,
    /// What the file says; `None` when it is not a workflow file at all.
    pub spec: Option<WorkflowSpec>,
    /// The checked plan; `None` when an error keeps it from running.
    pub plan: Option<Arc<Plan>>,
    /// Mistakes in the file.
    pub problems: Vec<Problem>,
}

impl Workflow {
    /// Its name, or its ID when the file has none.
    pub fn name(&self) -> String {
        self.spec
            .as_ref()
            .map(|spec| spec.name.trim().to_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| self.id.clone())
    }

    /// Whether triggers may start it: it is on and has no errors.
    pub fn is_active(&self) -> bool {
        self.plan.is_some() && self.spec.as_ref().is_some_and(|spec| spec.enabled)
    }

    fn read(path: &Path) -> Option<Self> {
        let id = path.file_stem()?.to_string_lossy().into_owned();
        let size = std::fs::metadata(path).ok()?.len();
        let text = if size > MAX_FILE_BYTES {
            Err("The file is larger than 1 MB".to_owned())
        } else {
            std::fs::read_to_string(path)
                .map_err(|error| format!("Could not read the file: {error}"))
        };
        let parsed = text.and_then(|text| spec::parse(&text).map_err(|error| error.0));
        Some(match parsed {
            Ok(spec) => {
                let (plan, problems) = compile::compile(&spec);
                Self {
                    id,
                    path: path.to_path_buf(),
                    spec: Some(spec),
                    plan: plan.map(Arc::new),
                    problems,
                }
            }
            Err(message) => Self {
                id,
                path: path.to_path_buf(),
                spec: None,
                plan: None,
                problems: vec![Problem {
                    severity: Severity::Error,
                    trigger: None,
                    step: None,
                    message,
                }],
            },
        })
    }
}

/// Why a workflow could not be saved.
#[derive(Debug, thiserror::Error)]
pub enum EditError {
    /// No workflow has this ID.
    #[error("There is no workflow “{0}”")]
    NotFound(String),
    /// The ID cannot be a file name.
    #[error("“{0}” cannot be a workflow ID")]
    BadId(String),
    /// Writing failed.
    #[error("Could not save the workflow: {0}")]
    Io(#[from] std::io::Error),
    /// The spec has no TOML form.
    #[error("Could not save the workflow: {0}")]
    Format(String),
}

type Listener = Box<dyn Fn() + Send + Sync>;

/// The workflows in a folder.
pub struct Library {
    folder: PathBuf,
    workflows: RwLock<Arc<[Arc<Workflow>]>>,
    listeners: Mutex<Vec<Listener>>,
}

impl std::fmt::Debug for Library {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Library")
            .field("folder", &self.folder)
            .finish_non_exhaustive()
    }
}

impl Library {
    /// Reads the workflows in `folder` (made when missing).
    pub fn open(folder: impl Into<PathBuf>) -> Arc<Self> {
        let library = Arc::new(Self {
            folder: folder.into(),
            workflows: RwLock::new(Arc::from([])),
            listeners: Mutex::new(Vec::new()),
        });
        if let Err(error) = std::fs::create_dir_all(&library.folder) {
            log::warn!(
                "cannot make the workflows folder {}: {error}",
                library.folder.display()
            );
        }
        library.reload();
        library
    }

    /// The folder.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Every workflow, by name.
    pub fn workflows(&self) -> Arc<[Arc<Workflow>]> {
        Arc::clone(
            &self
                .workflows
                .read()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }

    /// The workflow `id`.
    pub fn get(&self, id: &str) -> Option<Arc<Workflow>> {
        self.workflows()
            .iter()
            .find(|workflow| workflow.id == id)
            .cloned()
    }

    /// Calls `listener` after the workflows changed.
    pub fn on_change(&self, listener: impl Fn() + Send + Sync + 'static) {
        self.listeners
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Box::new(listener));
    }

    /// Reads the folder again and tells the listeners.
    pub fn reload(&self) {
        let mut paths: Vec<PathBuf> = std::fs::read_dir(&self.folder)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.path())
                    .filter(|path| {
                        path.extension().is_some_and(|ext| ext == "toml")
                            && path.is_file()
                            && !path
                                .file_name()
                                .is_some_and(|name| name.to_string_lossy().starts_with('.'))
                    })
                    .collect()
            })
            .unwrap_or_default();
        paths.sort();
        paths.truncate(MAX_WORKFLOWS);
        let mut workflows: Vec<Arc<Workflow>> = paths
            .iter()
            .filter_map(|path| Workflow::read(path))
            .map(Arc::new)
            .collect();
        workflows.sort_by_key(|workflow| (workflow.name().to_lowercase(), workflow.id.clone()));
        *self
            .workflows
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Arc::from(workflows);
        for listener in self
            .listeners
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
        {
            listener();
        }
    }

    /// Follows the folder, reading it again after changes.
    ///
    /// # Errors
    ///
    /// When the folder cannot be watched.
    pub fn watch(self: &Arc<Self>) -> std::io::Result<FileWatch> {
        let weak = Arc::downgrade(self);
        spellbar_config::watch_folder(&self.folder, false, move || {
            if let Some(library) = weak.upgrade() {
                library.reload();
            }
        })
    }

    /// The file's text, as it is on disk.
    ///
    /// # Errors
    ///
    /// When there is no such workflow or it cannot be read.
    pub fn source(&self, id: &str) -> Result<String, EditError> {
        let workflow = self
            .get(id)
            .ok_or_else(|| EditError::NotFound(id.to_owned()))?;
        Ok(std::fs::read_to_string(&workflow.path)?)
    }

    fn path(&self, id: &str) -> Result<PathBuf, EditError> {
        let valid = !id.is_empty()
            && id.len() <= 100
            && id
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'));
        if !valid {
            return Err(EditError::BadId(id.to_owned()));
        }
        Ok(self.folder.join(format!("{id}.toml")))
    }

    /// Writes `spec` to the workflow `id`'s file (replacing what was there) and reads the
    /// folder again.
    ///
    /// # Errors
    ///
    /// See [`EditError`].
    pub fn save(&self, id: &str, spec: &WorkflowSpec) -> Result<Arc<Workflow>, EditError> {
        let path = self.path(id)?;
        let text = spec::to_toml(spec).map_err(|error| EditError::Format(error.0))?;
        UserFile::new(&path).write(&text)?;
        self.reload();
        self.get(id)
            .ok_or_else(|| EditError::NotFound(id.to_owned()))
    }

    /// Writes the text of a workflow file as it is (the editor's source view).
    ///
    /// # Errors
    ///
    /// See [`EditError`].
    pub fn save_source(&self, id: &str, text: &str) -> Result<Arc<Workflow>, EditError> {
        let path = self.path(id)?;
        UserFile::new(&path).write(text)?;
        self.reload();
        self.get(id)
            .ok_or_else(|| EditError::NotFound(id.to_owned()))
    }

    /// Makes a new workflow called `name`, with a keyword trigger and a first step, and
    /// answers its ID (made from the name, numbered when taken).
    ///
    /// # Errors
    ///
    /// See [`EditError`].
    pub fn create(&self, name: &str) -> Result<Arc<Workflow>, EditError> {
        let mut stem = String::new();
        for c in name.trim().chars().flat_map(char::to_lowercase) {
            if c.is_alphanumeric() {
                stem.push(c);
            } else if !stem.is_empty() && !stem.ends_with('-') {
                stem.push('-');
            }
        }
        let stem = stem.trim_end_matches('-');
        let stem = if stem.is_empty() { "workflow" } else { stem };
        let stem: String = stem.chars().take(60).collect();
        let mut id = stem.clone();
        let mut number = 2;
        while self.folder.join(format!("{id}.toml")).exists() {
            id = format!("{stem}-{number}");
            number += 1;
        }
        let mut spec = WorkflowSpec::new(if name.trim().is_empty() {
            "New Workflow"
        } else {
            name.trim()
        });
        spec.triggers.push(TriggerSpec::default());
        let mut greeting = StepSpec::new(StepType::Template);
        greeting.text = "Hello from {{workflow.name}}".into();
        spec.steps.push(greeting);
        let mut hud = StepSpec::new(StepType::Hud);
        hud.text = "{{output}}".into();
        spec.steps.push(hud);
        self.save(&id, &spec)
    }

    /// Deletes the workflow `id`'s file.
    ///
    /// # Errors
    ///
    /// See [`EditError`].
    pub fn delete(&self, id: &str) -> Result<(), EditError> {
        let workflow = self
            .get(id)
            .ok_or_else(|| EditError::NotFound(id.to_owned()))?;
        std::fs::remove_file(&workflow.path)?;
        self.reload();
        Ok(())
    }
}
