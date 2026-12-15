//! The command line side of `spellbar <command>`: hands the parsed command line to the running
//! app over the control socket, or starts the app when none answers.

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::cli::{self, CommandLine, Invocation};
use crate::control::protocol::{ClientMessage, Envelope, ServerMessage};
use crate::control::{self, Endpoint, SendError};
use crate::links::Request;

/// How long a request may take in the app, such as launching an application.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// How long `choose` waits for an app it started to listen.
const START_TIMEOUT: Duration = Duration::from_secs(20);

/// Exit code: done, or chosen.
const SUCCESS: i32 = 0;
/// Exit code: the request failed in the app, or the user chose nothing.
const FAILED: i32 = 1;
/// Exit code: the command line was wrong or the app could not be reached.
const ERROR: i32 = 2;

/// Runs the binary: parses the command line, then becomes the app or asks the running one.
/// Returns the exit code.
pub fn main() -> i32 {
    let args: Vec<OsString> = std::env::args_os().collect();
    let command_line = match cli::parse(&args) {
        Ok(command_line) => command_line,
        Err(error) => {
            let _ = error.print();
            return error.exit_code();
        }
    };
    let CommandLine {
        invocation,
        in_process,
    } = command_line;
    if in_process {
        crate::run(Some(invocation));
        return SUCCESS;
    }
    let endpoint = Endpoint::for_current_user();
    match invocation {
        Invocation::Launch => {
            // A running app just shows its bar; otherwise this process becomes the app.
            let show = Envelope::new(ClientMessage::Request {
                request: Request::Show,
                origin: crate::links::Origin::CommandLine,
            });
            if control::send(&endpoint, &show, Some(REQUEST_TIMEOUT)).is_err() {
                crate::run(None);
            }
            SUCCESS
        }
        Invocation::Request { request, origin } => {
            let invalid = match &request {
                Request::Invalid { reason } => Some(reason.clone()),
                _ => None,
            };
            let envelope = Envelope::new(ClientMessage::Request { request, origin });
            match invalid {
                // The app shows the problem too (starting if need be), for whoever opened the
                // link without a terminal; it answers with the same reason, printed once here.
                Some(reason) => {
                    let _ = request_app(&endpoint, &envelope, &args[1..], Quiet::Failures);
                    eprintln!("spellbar: {reason}");
                    ERROR
                }
                None => request_app(&endpoint, &envelope, &args[1..], Quiet::No),
            }
        }
        Invocation::Choose(options) => {
            let mut input = Vec::new();
            if let Err(error) = io::stdin().lock().read_to_end(&mut input) {
                eprintln!("spellbar: cannot read standard input: {error}");
                return ERROR;
            }
            let choices = spellbar_builtins::choose::parse_choices(&input);
            if choices.is_empty() {
                eprintln!("spellbar: nothing to choose from on standard input");
                return FAILED;
            }
            choose(
                &endpoint,
                &Envelope::new(ClientMessage::Choose {
                    choices,
                    prompt: options.prompt,
                    multi: options.multi,
                }),
            )
        }
    }
}

/// Whether [`request_app`] prints what the app says went wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Quiet {
    No,
    /// The caller prints it.
    Failures,
}

/// Sends a fire-and-forget request; starts the app with it when none runs.
fn request_app(endpoint: &Endpoint, envelope: &Envelope, args: &[OsString], quiet: Quiet) -> i32 {
    match control::send(endpoint, envelope, Some(REQUEST_TIMEOUT)) {
        Ok(ServerMessage::Done) => SUCCESS,
        Ok(ServerMessage::Failed { message }) => {
            if quiet == Quiet::No {
                eprintln!("spellbar: {message}");
            }
            FAILED
        }
        Ok(other) => {
            eprintln!("spellbar: unexpected answer from the app: {other:?}");
            ERROR
        }
        Err(SendError::NotRunning(_)) => match start_app(args) {
            Ok(()) => SUCCESS,
            Err(error) => {
                eprintln!("spellbar: cannot start the app: {error}");
                ERROR
            }
        },
        Err(SendError::Io(error)) => {
            eprintln!("spellbar: cannot reach the app at {endpoint}: {error}");
            ERROR
        }
    }
}

/// Asks the app for a choice, starting it first if needed, and prints the chosen lines.
fn choose(endpoint: &Endpoint, envelope: &Envelope) -> i32 {
    if !control::is_listening(endpoint) {
        if let Err(error) = start_app(&[]) {
            eprintln!("spellbar: cannot start the app: {error}");
            return ERROR;
        }
        let deadline = Instant::now() + START_TIMEOUT;
        while !control::is_listening(endpoint) {
            if Instant::now() > deadline {
                eprintln!("spellbar: the app did not start listening at {endpoint}");
                return ERROR;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    match control::send(endpoint, envelope, None) {
        Ok(ServerMessage::Chosen { lines }) => {
            let mut stdout = io::stdout().lock();
            for line in lines {
                if writeln!(stdout, "{line}").is_err() {
                    // The reader went away (a closed pipe); there is no one to tell.
                    return ERROR;
                }
            }
            if stdout.flush().is_err() {
                return ERROR;
            }
            SUCCESS
        }
        Ok(ServerMessage::Cancelled) => FAILED,
        Ok(ServerMessage::Failed { message }) => {
            eprintln!("spellbar: {message}");
            ERROR
        }
        Ok(other) => {
            eprintln!("spellbar: unexpected answer from the app: {other:?}");
            ERROR
        }
        Err(error) => {
            eprintln!("spellbar: cannot reach the app at {endpoint}: {error}");
            ERROR
        }
    }
}

/// Starts the app in the background with `args`, carried out in that process: it becomes the
/// app, or hands them to a running app the socket could not reach. The command line returns
/// right away instead of running as the app in the terminal.
fn start_app(args: &[OsString]) -> io::Result<()> {
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg("--in-process")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(home) = std::env::home_dir() {
        // Don't keep the terminal's folder (maybe on a removable disk) busy.
        command.current_dir(home);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Out of the terminal's process group, so Ctrl+C there does not stop the app.
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    command.spawn().map(drop)
}
