//! Running script commands (SCRIPT-1): starting a script with its arguments, reading its
//! output and stopping it together with everything it started.
//!
//! - **macOS and Linux** run the file itself, so the kernel honours its shebang line
//!   (`#!/bin/bash`, `#!/usr/bin/env python3`). The file needs the executable bit;
//!   [`spawn`] answers [`LaunchError::NotExecutable`] otherwise, and [`make_executable`]
//!   fixes it. Each script gets a process group of its own, so [`ProcessHandle::terminate`]
//!   reaches the programs it started too. Applications started from the Dock or a desktop
//!   launcher get a minimal `PATH`, so scripts get the `PATH` of the user's login shell
//!   instead, resolved once in the background ([`prepare_environment`]).
//! - **Windows** has no shebang lines and no executable bit: the extension decides the
//!   program (see [`interpreter`]). Scripts run without a console window, in a job object
//!   that [`ProcessHandle::terminate`] ends as a whole.
//!
//! Standard input is empty; standard output and error are pipes for the caller to read.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, ExitStatus};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod unsupported;
#[cfg(windows)]
mod win;

#[cfg(any(target_os = "linux", target_os = "macos"))]
use unix as sys;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
use unsupported as sys;
#[cfg(windows)]
use win as sys;

/// What to run.
#[derive(Debug, Clone, Copy)]
pub struct Launch<'a> {
    /// The script file.
    pub script: &'a Path,
    /// Its arguments, passed as they are (one argv entry each).
    pub args: &'a [String],
    /// The folder it runs in.
    pub working_dir: &'a Path,
    /// Variables set on top of the inherited environment.
    pub env: &'a [(String, String)],
    /// Give the script a pipe for its standard input ([`ScriptProcess::take_stdin`]);
    /// otherwise it reads nothing (the null device).
    pub stdin: bool,
}

/// Why a script could not be started.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum LaunchError {
    /// The script file does not exist (any more).
    #[error("{} does not exist", .0.display())]
    NotFound(PathBuf),
    /// The script lacks the executable bit (macOS and Linux); see [`make_executable`].
    #[error("{} is not executable", .0.display())]
    NotExecutable(PathBuf),
    /// Nothing on this system runs files of this kind (Windows).
    #[error("{message}")]
    NoInterpreter {
        /// What is missing and how to get it, for the user.
        message: String,
    },
    /// The working folder does not exist.
    #[error("the folder {} does not exist", .0.display())]
    NoWorkingDir(PathBuf),
    /// The operating system refused to start the program.
    #[error("could not start {program}: {source}")]
    Spawn {
        /// The program that was started: the script or its interpreter.
        program: String,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// Scripts cannot run on this platform.
    #[error("script commands are not supported on this platform")]
    Unsupported,
}

/// A running script.
#[derive(Debug)]
pub struct ScriptProcess {
    child: Child,
    handle: ProcessHandle,
}

impl ScriptProcess {
    /// The script's standard input, when it was started with [`Launch::stdin`]; `None` once
    /// taken or without it. Dropping it closes the pipe, so the script reads its end.
    pub fn take_stdin(&mut self) -> Option<ChildStdin> {
        self.child.stdin.take()
    }

    /// The script's standard output; `None` once taken.
    pub fn take_stdout(&mut self) -> Option<ChildStdout> {
        self.child.stdout.take()
    }

    /// The script's standard error; `None` once taken.
    pub fn take_stderr(&mut self) -> Option<ChildStderr> {
        self.child.stderr.take()
    }

    /// A handle that stops the script from any thread.
    pub fn handle(&self) -> ProcessHandle {
        self.handle.clone()
    }

    /// The exit status, if the script has finished.
    ///
    /// # Errors
    ///
    /// Fails when the operating system cannot report the process's state.
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        let status = self.child.try_wait()?;
        if status.is_some() {
            self.handle.inner.exited.store(true, Ordering::Release);
        }
        Ok(status)
    }

    /// Waits for the script to finish.
    ///
    /// # Errors
    ///
    /// Fails when the operating system cannot report the process's state.
    pub fn wait(&mut self) -> io::Result<ExitStatus> {
        let status = self.child.wait()?;
        self.handle.inner.exited.store(true, Ordering::Release);
        Ok(status)
    }
}

/// Stops a running script and the programs it started. Cheap to clone.
#[derive(Debug, Clone)]
pub struct ProcessHandle {
    inner: Arc<HandleInner>,
}

#[derive(Debug)]
struct HandleInner {
    pid: u32,
    /// Set once the script was waited for; its process ID may then belong to another
    /// process, so nothing is sent to it any more.
    exited: AtomicBool,
    tree: sys::Tree,
}

impl ProcessHandle {
    /// Asks the script and everything it started to stop: `SIGTERM` to its process group on
    /// macOS and Linux, so scripts can clean up; on Windows the job ends at once.
    pub fn terminate(&self) {
        if !self.inner.exited.load(Ordering::Acquire) {
            sys::terminate(self.inner.pid, &self.inner.tree);
        }
    }

    /// Ends the script and everything it started at once (`SIGKILL`), for scripts that
    /// ignore [`terminate`](Self::terminate).
    pub fn kill(&self) {
        if !self.inner.exited.load(Ordering::Acquire) {
            sys::kill(self.inner.pid, &self.inner.tree);
        }
    }
}

/// Starts a script; see the module documentation for how each platform runs it.
///
/// # Errors
///
/// See [`LaunchError`].
pub fn spawn(launch: &Launch<'_>) -> Result<ScriptProcess, LaunchError> {
    if !launch.script.is_file() {
        return Err(LaunchError::NotFound(launch.script.to_path_buf()));
    }
    if !launch.working_dir.is_dir() {
        return Err(LaunchError::NoWorkingDir(launch.working_dir.to_path_buf()));
    }
    let (child, tree) = sys::spawn(launch)?;
    Ok(ScriptProcess {
        handle: ProcessHandle {
            inner: Arc::new(HandleInner {
                pid: child.id(),
                exited: AtomicBool::new(false),
                tree,
            }),
        },
        child,
    })
}

/// The program and leading arguments that run `script`, before the script's own arguments.
/// On macOS and Linux that is the script itself (its shebang line picks the interpreter); on
/// Windows it depends on the extension:
///
/// | Extension | Runs with |
/// | --- | --- |
/// | `.ps1` | `powershell -NoProfile -ExecutionPolicy Bypass -File` |
/// | `.bat`, `.cmd` | `cmd /C`, with the standard library's escaping for batch files |
/// | `.py`, `.pyw` | the `py` launcher, else `python` |
/// | `.js`, `.mjs`, `.cjs` | `node` |
/// | `.sh`, `.bash` | Git for Windows' `bash` |
/// | `.exe`, `.com` | the file itself |
///
/// # Errors
///
/// [`LaunchError::NoInterpreter`] when nothing runs the file.
pub fn interpreter(script: &Path) -> Result<Vec<OsString>, LaunchError> {
    sys::interpreter(script)
}

/// Whether the file may be run directly: it has the executable bit on macOS and Linux.
/// Always `true` on Windows, which goes by the extension.
pub fn is_executable(script: &Path) -> bool {
    sys::is_executable(script)
}

/// Whether scripts need the executable bit on this platform.
pub const NEEDS_EXECUTABLE_BIT: bool = cfg!(unix);

/// Gives the file the executable bit wherever it is readable (`chmod +x` limited to who can
/// read it). Does nothing on Windows.
///
/// # Errors
///
/// Fails when the file's permissions cannot be read or changed.
pub fn make_executable(script: &Path) -> crate::Result<()> {
    sys::make_executable(script)
}

/// Resolves the login shell's `PATH` on a background thread, so the first script starts
/// without waiting for it. Call once at startup; later calls do nothing.
pub fn prepare_environment() {
    sys::prepare_environment();
}

/// The signal that ended a script, on macOS and Linux.
pub fn exit_signal(status: &ExitStatus) -> Option<i32> {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt as _;
        status.signal()
    }
    #[cfg(not(unix))]
    {
        let _ = status;
        None
    }
}

/// Looks `program` up in the folders of `path` (a `PATH` value). On Windows, names without an
/// extension also match with `.exe`, `.cmd` and `.bat`.
pub fn find_program(program: &str, path: &std::ffi::OsStr) -> Option<PathBuf> {
    let candidates: Vec<String> = if cfg!(windows) && Path::new(program).extension().is_none() {
        ["exe", "cmd", "bat"]
            .iter()
            .map(|ext| format!("{program}.{ext}"))
            .collect()
    } else {
        vec![program.to_owned()]
    };
    std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .flat_map(|dir| candidates.iter().map(move |name| dir.join(name)))
        .find(|candidate| candidate.is_file() && is_executable(candidate))
}

#[cfg(test)]
mod tests;
