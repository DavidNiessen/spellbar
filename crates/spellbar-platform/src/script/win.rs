//! Scripts on Windows: the extension picks the program, which runs without a console
//! window inside a job object, so stopping a script also stops what it started.

use std::ffi::{OsStr, OsString};
use std::os::windows::io::AsRawHandle as _;
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, TerminateJobObject,
};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::core::PCWSTR;

use super::{Launch, LaunchError, find_program};

/// The job object a script runs in; `None` when it could not be created, and then only the
/// script itself (and its children, through `taskkill /T`) can be stopped.
#[derive(Debug)]
pub(super) struct Tree(Option<Job>);

#[derive(Debug)]
struct Job(HANDLE);

// SAFETY: a job handle is a kernel handle, usable from any thread; it is only closed in Drop.
unsafe impl Send for Job {}
// SAFETY: as above; TerminateJobObject may be called concurrently.
unsafe impl Sync for Job {}

impl Drop for Job {
    fn drop(&mut self) {
        // Closing the handle does not end the processes: the job has no kill-on-close limit,
        // so programs a script started on purpose keep running after it finished.
        // SAFETY: the handle came from CreateJobObjectW and is closed exactly once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Exit code of processes ended through their job.
const TERMINATED: u32 = 1;

pub(super) fn spawn(launch: &Launch<'_>) -> Result<(Child, Tree), LaunchError> {
    let argv = interpreter(launch.script)?;
    let (program, leading) = argv.split_first().ok_or(LaunchError::Unsupported)?;
    let mut command = Command::new(program);
    command
        .args(leading)
        .args(launch.args)
        .current_dir(launch.working_dir)
        .stdin(if launch.stdin {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW.0);
    for (key, value) in launch.env {
        command.env(key, value);
    }
    let child = command.spawn().map_err(|source| LaunchError::Spawn {
        program: Path::new(program).display().to_string(),
        source,
    })?;
    let job = create_job(&child);
    Ok((child, Tree(job)))
}

/// Puts the new process into a job of its own. Programs it starts from now on join the job.
fn create_job(child: &Child) -> Option<Job> {
    // SAFETY: no security attributes and no name; the returned handle is owned by `Job`.
    let job = match unsafe { CreateJobObjectW(None, PCWSTR::null()) } {
        Ok(handle) => Job(handle),
        Err(error) => {
            log::warn!("cannot create a job object for a script: {error}");
            return None;
        }
    };
    let process = HANDLE(child.as_raw_handle());
    // SAFETY: both handles are valid; the child's handle is owned by `child`, which outlives
    // this call.
    match unsafe { AssignProcessToJobObject(job.0, process) } {
        Ok(()) => Some(job),
        Err(error) => {
            log::warn!("cannot put a script into a job object: {error}");
            None
        }
    }
}

pub(super) fn terminate(pid: u32, tree: &Tree) {
    kill(pid, tree);
}

pub(super) fn kill(pid: u32, tree: &Tree) {
    if let Some(job) = &tree.0 {
        // SAFETY: the job handle stays open until the tree is dropped.
        match unsafe { TerminateJobObject(job.0, TERMINATED) } {
            Ok(()) => return,
            Err(error) => log::warn!("cannot end a script's job: {error}"),
        }
    }
    let ended = Command::new("taskkill")
        .args(["/T", "/F", "/PID", &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .status();
    if let Err(error) = ended {
        log::warn!("cannot end script process {pid}: {error}");
    }
}

pub(super) fn interpreter(script: &Path) -> Result<Vec<OsString>, LaunchError> {
    let extension = script
        .extension()
        .and_then(OsStr::to_str)
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let path = std::env::var_os("PATH").unwrap_or_default();
    let script = script.as_os_str().to_owned();
    let with = |program: PathBuf, args: &[&str]| {
        let mut argv = vec![program.into_os_string()];
        argv.extend(args.iter().map(OsString::from));
        argv.push(script.clone());
        argv
    };
    match extension.as_str() {
        // The standard library runs batch files through `cmd /C` and escapes their arguments
        // for it, refusing arguments it cannot pass safely.
        "bat" | "cmd" | "exe" | "com" => Ok(vec![script.clone()]),
        "ps1" => {
            let powershell = find_program("powershell", &path)
                .or_else(system_powershell)
                .ok_or_else(|| missing("Windows PowerShell is not available."))?;
            Ok(with(
                powershell,
                &["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"],
            ))
        }
        "py" | "pyw" => find_program("py", &path)
            .or_else(|| find_program("python", &path))
            .map(|python| with(python, &[]))
            .ok_or_else(|| missing("Python is not installed. Install it from python.org.")),
        "js" | "mjs" | "cjs" => find_program("node", &path)
            .map(|node| with(node, &[]))
            .ok_or_else(|| missing("Node.js is not installed. Install it from nodejs.org.")),
        "sh" | "bash" => git_bash(&path).map(|bash| with(bash, &[])).ok_or_else(|| {
            missing("Shell scripts need Git for Windows, which brings Git Bash. Install it from git-scm.com.")
        }),
        "" => Err(missing(
            "Windows runs scripts by their extension; give the file one, such as .ps1 or .py.",
        )),
        other => Err(missing(&format!("Spellbar cannot run .{other} files."))),
    }
}

fn missing(message: &str) -> LaunchError {
    LaunchError::NoInterpreter {
        message: message.to_owned(),
    }
}

fn system_powershell() -> Option<PathBuf> {
    let root = std::env::var_os("SystemRoot")?;
    let path = Path::new(&root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    path.is_file().then_some(path)
}

/// Git for Windows' `bash.exe`: next to the `git` on `PATH`, or in the usual install folders.
/// The `bash.exe` in System32 starts WSL instead and is never used.
fn git_bash(path: &OsStr) -> Option<PathBuf> {
    let beside_git = find_program("git", path).and_then(|git| {
        // git.exe lives in <Git>\cmd or <Git>\bin; bash.exe in <Git>\bin.
        let root = git.parent()?.parent()?;
        Some(root.join(r"bin\bash.exe"))
    });
    let installed = ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(|dir| Path::new(&dir).join(r"Git\bin\bash.exe"))
        .chain(
            std::env::var_os("LOCALAPPDATA")
                .map(|dir| Path::new(&dir).join(r"Programs\Git\bin\bash.exe")),
        );
    beside_git
        .into_iter()
        .chain(installed)
        .find(|candidate| candidate.is_file())
}

pub(super) fn is_executable(script: &Path) -> bool {
    script.is_file()
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the same signature as on Unix, where it can fail"
)]
pub(super) fn make_executable(_script: &Path) -> crate::Result<()> {
    Ok(())
}

pub(super) fn prepare_environment() {}
