//! Spellbar's AI sidecar (AI-1): runs on-device language models with llama.cpp.
//!
//! The app starts it with piped standard input and output on the first AI request and talks
//! to it with the framed JSON protocol of [`spellbar_ai::ipc`]. One worker thread owns the
//! loaded model and answers requests one at a time, streaming the answer token by token;
//! this thread reads the app's messages, so a cancel reaches a running answer between two
//! tokens. The model stays loaded between requests and is replaced when a request names
//! another one; the app stops the whole process after its idle time, which is what gives the
//! memory back.
//!
//! Native inference code is the likeliest part of Spellbar to crash, which is why it runs
//! here: a crash takes down this process only, and the app starts it again on the next
//! request.

#[cfg(feature = "llama")]
mod llama;
mod worker;

use std::collections::HashSet;
use std::io::{self, BufReader, BufWriter};
use std::sync::{Arc, Mutex, PoisonError};

use spellbar_ai::ipc::{self, PROTOCOL_VERSION, ToApp, ToHost};

use crate::worker::{Job, Worker};

/// Sends frames to the app; shared by both threads.
#[derive(Clone)]
pub(crate) struct Outbox(Arc<Mutex<BufWriter<io::Stdout>>>);

impl Outbox {
    /// Sends a message. A broken pipe means the app is gone: exit.
    pub(crate) fn send(&self, message: &ToApp) {
        let mut out = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Err(error) = ipc::write_frame(&mut *out, message) {
            eprintln!("spellbar-ai-host: cannot write to the app: {error}");
            std::process::exit(1);
        }
    }
}

/// Calls the app cancelled, until the worker reaches them.
pub(crate) type Cancelled = Arc<Mutex<HashSet<u64>>>;

fn main() {
    let outbox = Outbox(Arc::new(Mutex::new(BufWriter::new(io::stdout()))));
    let mut input = BufReader::new(io::stdin());

    match ipc::read_frame::<ToHost>(&mut input) {
        Ok(Some(ToHost::Hello { protocol })) if protocol == PROTOCOL_VERSION => {}
        Ok(Some(ToHost::Hello { protocol })) => {
            eprintln!(
                "spellbar-ai-host: the app speaks protocol {protocol}, this sidecar {PROTOCOL_VERSION}"
            );
            std::process::exit(2);
        }
        other => {
            eprintln!("spellbar-ai-host: expected hello, got {other:?}");
            std::process::exit(2);
        }
    }

    let cancelled: Cancelled = Arc::default();
    let worker = Worker::spawn(outbox.clone(), Arc::clone(&cancelled));
    outbox.send(&ToApp::Hello {
        protocol: PROTOCOL_VERSION,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        backends: worker::backends(),
    });

    loop {
        let message = match ipc::read_frame::<ToHost>(&mut input) {
            Ok(Some(message)) => message,
            // The app closed the pipe: it quit or stopped this sidecar.
            Ok(None) => break,
            Err(error) => {
                eprintln!("spellbar-ai-host: unreadable message: {error}");
                break;
            }
        };
        match message {
            ToHost::Hello { .. } => {}
            ToHost::Generate { call, request } => worker.send(Job::Generate { call, request }),
            ToHost::Cancel { call } => {
                cancelled
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(call);
            }
            ToHost::Unload => worker.send(Job::Unload),
            ToHost::Shutdown => break,
        }
    }
    // Leave without unwinding the worker: a running answer must not keep the process alive.
    std::process::exit(0);
}
