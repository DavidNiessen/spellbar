//! The worker thread: owns the loaded model and answers requests one at a time.

use std::path::{Path, PathBuf};
use std::sync::PoisonError;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Instant;

use spellbar_ai::engine::{self, Model, Scripted};
use spellbar_ai::ipc::{FinishReason, GenerateRequest, ModelSpec, Outcome, ToApp, Usage};

use crate::{Cancelled, Outbox};

/// Work for the worker.
pub(crate) enum Job {
    /// Answer a request.
    Generate {
        call: u64,
        request: Box<GenerateRequest>,
    },
    /// Free the loaded model.
    Unload,
}

/// The worker thread's queue.
pub(crate) struct Worker {
    jobs: Sender<Job>,
}

impl Worker {
    /// Starts the worker.
    pub(crate) fn spawn(outbox: Outbox, cancelled: Cancelled) -> Self {
        let (jobs, queue) = mpsc::channel::<Job>();
        let spawned = thread::Builder::new()
            .name("inference".into())
            // llama.cpp's own threads do the heavy work; this one needs room for its frames.
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let mut runtime = Runtime::default();
                for job in queue {
                    match job {
                        Job::Generate { call, request } => {
                            runtime.answer(call, &request, &outbox, &cancelled);
                        }
                        Job::Unload => runtime.loaded = None,
                    }
                }
            });
        if let Err(error) = spawned {
            eprintln!("spellbar-ai-host: cannot start the inference thread: {error}");
            std::process::exit(1);
        }
        Self { jobs }
    }

    /// Queues a job.
    pub(crate) fn send(&self, job: Job) {
        // The worker only stops when the process does.
        let _ = self.jobs.send(job);
    }
}

/// The inference backends this sidecar can use.
pub(crate) fn backends() -> Vec<String> {
    #[cfg(feature = "llama")]
    {
        crate::llama::backends()
    }
    #[cfg(not(feature = "llama"))]
    {
        Vec::new()
    }
}

/// What is loaded, and with which settings.
enum Loaded {
    Scripted(Box<Scripted>),
    #[cfg(feature = "llama")]
    Llama(Box<crate::llama::Loaded>),
}

#[derive(Default)]
struct Runtime {
    loaded: Option<(LoadKey, Loaded)>,
    #[cfg(feature = "llama")]
    llama: Option<crate::llama::Backend>,
}

/// Settings that need the model loaded again when they change.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LoadKey {
    path: PathBuf,
    gpu: bool,
}

impl Runtime {
    fn answer(
        &mut self,
        call: u64,
        request: &GenerateRequest,
        outbox: &Outbox,
        cancelled: &Cancelled,
    ) {
        let is_cancelled = || {
            cancelled
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .contains(&call)
        };
        let outcome = if is_cancelled() {
            Outcome::Finished {
                reason: FinishReason::Cancelled,
                usage: Usage::default(),
                tool_calls: Vec::new(),
            }
        } else {
            match self.load(&request.model) {
                Ok(load_ms) => match self.session(&request.model) {
                    Ok(mut session) => engine::generate(
                        session.as_mut(),
                        request,
                        load_ms,
                        &is_cancelled,
                        &mut |text| {
                            outbox.send(&ToApp::Token {
                                call,
                                text: text.to_owned(),
                            });
                        },
                    ),
                    Err(error) => Outcome::Failed { error },
                },
                Err(error) => Outcome::Failed { error },
            }
        };
        cancelled
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&call);
        outbox.send(&ToApp::Done { call, outcome });
    }

    /// Loads the model of `spec` unless it is loaded; answers how long that took.
    fn load(&mut self, spec: &ModelSpec) -> Result<u64, String> {
        let key = LoadKey {
            path: spec.path.clone(),
            gpu: spec.gpu,
        };
        if self
            .loaded
            .as_ref()
            .is_some_and(|(loaded, _)| *loaded == key)
        {
            return Ok(0);
        }
        // Free the old model first, so two never share the memory.
        self.loaded = None;
        let started = Instant::now();
        let loaded = if is_scripted(&spec.path) {
            let text = std::fs::read_to_string(&spec.path)
                .map_err(|error| format!("Cannot read {}: {error}", spec.path.display()))?;
            Loaded::Scripted(Box::new(Scripted::parse(&text)?))
        } else {
            self.load_gguf(spec)?
        };
        self.loaded = Some((key, loaded));
        Ok(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX))
    }

    #[cfg(feature = "llama")]
    fn load_gguf(&mut self, spec: &ModelSpec) -> Result<Loaded, String> {
        if self.llama.is_none() {
            self.llama = Some(crate::llama::Backend::init()?);
        }
        let backend = self.llama.as_ref().ok_or("no inference backend")?;
        Ok(Loaded::Llama(Box::new(backend.load(spec)?)))
    }

    #[cfg(not(feature = "llama"))]
    #[expect(clippy::unused_self, reason = "the same shape as with llama.cpp")]
    fn load_gguf(&mut self, _spec: &ModelSpec) -> Result<Loaded, String> {
        Err("This build of Spellbar runs no models.".into())
    }

    /// A session on the loaded model for one request.
    fn session(&mut self, spec: &ModelSpec) -> Result<Box<dyn Model + '_>, String> {
        match &mut self.loaded {
            Some((_, Loaded::Scripted(model))) => {
                if spec.context_length > 0 {
                    model.context_length = model.context_length.min(spec.context_length);
                }
                Ok(Box::new(model.as_mut()))
            }
            #[cfg(feature = "llama")]
            Some((_, Loaded::Llama(model))) => {
                let backend = self.llama.as_ref().ok_or("no inference backend")?;
                Ok(Box::new(model.session(backend, spec)?))
            }
            None => Err("No model is loaded".into()),
        }
    }
}

/// Scripted models run only when the environment asks for them, so a stray file can never
/// stand in for a real model.
fn is_scripted(path: &Path) -> bool {
    std::env::var_os("SPELLBAR_AI_SCRIPTED").is_some()
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(Scripted::EXTENSION))
}
