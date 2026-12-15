//! Spellbar's plugin host (EXT-2): a sidecar process that runs plugin JavaScript.
//!
//! The app starts it with piped standard input and output and talks to it with the framed
//! JSON protocol of [`spellbar_plugin::ipc`]. Every plugin gets its own thread with its own
//! QuickJS runtime, so plugins share no JavaScript state and one plugin's memory limit, CPU
//! slice and timeout never affect another. Plugin code has no I/O of its own: the only way
//! out is a host API call, which goes to the app with the plugin's ID and is checked there.
//!
//! When the host crashes (a bug in native code, an abort), only this process goes away; the
//! app restarts it and disables a plugin that keeps taking it down.

mod memory;
mod worker;

use std::collections::HashMap;
use std::io::{self, BufReader, BufWriter, Write};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::Value;
use spellbar_plugin::PluginId;
use spellbar_plugin::ipc::{
    self, ApiError, PROTOCOL_VERSION, RunError, RunErrorKind, RunOutcome, ToApp, ToHost,
};

use crate::worker::{Job, Worker};

/// Sends frames to the app; shared by every thread.
#[derive(Clone)]
pub(crate) struct Outbox(Arc<Mutex<BufWriter<io::Stdout>>>);

impl Outbox {
    /// Sends a message. A broken pipe means the app is gone: exit.
    pub(crate) fn send(&self, message: &ToApp) {
        let mut out = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Err(error) = ipc::write_frame(&mut *out, message) {
            eprintln!("spellbar-plugin-host: cannot write to the app: {error}");
            std::process::exit(1);
        }
    }
}

/// Who waits for the answer to a host API call.
pub(crate) enum Waiting {
    /// A plugin thread blocked in a synchronous call.
    Sync(Sender<Result<Value, ApiError>>),
    /// A plugin thread that resolves a promise when the answer arrives as a job.
    Async(Sender<Job>),
}

/// Waiting host API calls, by the host's call number.
pub(crate) type Replies = Arc<Mutex<HashMap<u64, Waiting>>>;

fn main() {
    let outbox = Outbox(Arc::new(Mutex::new(BufWriter::new(io::stdout()))));
    let mut input = BufReader::new(io::stdin());

    match ipc::read_frame::<ToHost>(&mut input) {
        Ok(Some(ToHost::Hello { protocol })) if protocol == PROTOCOL_VERSION => {}
        Ok(Some(ToHost::Hello { protocol })) => {
            eprintln!(
                "spellbar-plugin-host: the app speaks protocol {protocol}, this host {PROTOCOL_VERSION}"
            );
            std::process::exit(2);
        }
        other => {
            eprintln!("spellbar-plugin-host: expected hello, got {other:?}");
            std::process::exit(2);
        }
    }
    outbox.send(&ToApp::Hello {
        protocol: PROTOCOL_VERSION,
        version: env!("CARGO_PKG_VERSION").to_owned(),
    });

    let replies: Replies = Arc::default();
    let mut workers: HashMap<PluginId, Worker> = HashMap::new();
    loop {
        let message = match ipc::read_frame::<ToHost>(&mut input) {
            Ok(Some(message)) => message,
            // The app closed the pipe: it quit or stopped this host.
            Ok(None) => break,
            Err(error) => {
                eprintln!("spellbar-plugin-host: unreadable message: {error}");
                break;
            }
        };
        match message {
            ToHost::Hello { .. } => {}
            ToHost::Run {
                call,
                plugin,
                command,
                mode,
                source,
                limits,
                launch,
            } => {
                let worker = workers.entry(plugin.clone()).or_insert_with(|| {
                    Worker::spawn(plugin.clone(), outbox.clone(), Arc::clone(&replies))
                });
                worker.send(Job::Run {
                    call,
                    command,
                    mode,
                    source,
                    limits,
                    launch,
                });
            }
            ToHost::Action {
                call,
                plugin,
                view,
                handler,
                args,
            } => match workers.get(&plugin) {
                Some(worker) => worker.send(Job::Action {
                    call,
                    view,
                    handler,
                    args,
                }),
                None => outbox.send(&ToApp::Result {
                    call,
                    outcome: RunOutcome::Failed {
                        error: RunError::new(
                            RunErrorKind::Unknown,
                            "the plugin is not running; open the command again",
                        ),
                    },
                }),
            },
            ToHost::Release { plugin, view } => {
                if let Some(worker) = workers.get(&plugin) {
                    worker.send(Job::Release { view });
                }
            }
            ToHost::Unload { plugin } => {
                // Dropping the worker closes its queue; the thread ends after its current job.
                workers.remove(&plugin);
            }
            ToHost::ApiReply { call, result } => route_reply(&replies, call, result),
            ToHost::Shutdown => break,
        }
    }
    // Workers may be busy in plugin code; exiting ends them.
    let _ = io::stdout().flush();
    std::process::exit(0);
}

/// Hands the answer of a host API call to the plugin thread that waits for it.
fn route_reply(replies: &Replies, call: u64, result: Result<Value, ApiError>) {
    let waiting = replies
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&call);
    // The worker may have given up waiting (timeout) or ended; nothing to do then.
    match waiting {
        Some(Waiting::Sync(sender)) => {
            let _ = sender.send(result);
        }
        Some(Waiting::Async(jobs)) => {
            let _ = jobs.send(Job::Reply { call, result });
        }
        None => {}
    }
}
