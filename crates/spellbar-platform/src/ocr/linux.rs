//! Text recognition with Tesseract, when it is installed.
//!
//! Linux has no text recognition of its own; most distributions package Tesseract
//! (`tesseract-ocr` on Debian and Ubuntu, `tesseract` on Fedora and Arch) with English and one
//! package per further language. The program is found on the `PATH`, asked for its languages
//! once a minute at most, and run with the image as a file or, for copied images, on its
//! standard input. It runs with a single thread and is stopped after [`TIMEOUT`].

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::OcrStatus;
use crate::{Error, Result};

const ENGINE: &str = "Tesseract";
/// Longest recognition of one image.
const TIMEOUT: Duration = Duration::from_mins(1);
/// How long a status is trusted.
const STATUS_TTL: Duration = Duration::from_mins(1);
/// Longest text read from Tesseract.
const MAX_OUTPUT: u64 = 4 * 1024 * 1024;

const MISSING: &str = "Install Tesseract to recognize text in images: the tesseract-ocr \
                       package on Debian and Ubuntu, tesseract on Fedora and Arch, with the \
                       language packages you need.";

/// What is known about the installed Tesseract.
#[derive(Debug, Clone)]
struct Probe {
    at: Instant,
    program: Option<PathBuf>,
    languages: Option<String>,
}

static PROBE: Mutex<Option<Probe>> = Mutex::new(None);

fn probe() -> Probe {
    let mut cached = PROBE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(probe) = cached.as_ref()
        && probe.at.elapsed() < STATUS_TTL
    {
        return probe.clone();
    }
    let program = find_program();
    let languages = program.as_deref().and_then(|program| {
        let output = Command::new(program)
            .arg("--list-langs")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let locales: Vec<String> = ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .filter_map(|name| std::env::var(name).ok())
            .collect();
        let locales: Vec<&str> = locales.iter().map(String::as_str).collect();
        super::tesseract_langs::choose(&String::from_utf8_lossy(&output.stdout), &locales)
    });
    let probe = Probe {
        at: Instant::now(),
        program,
        languages,
    };
    *cached = Some(probe.clone());
    probe
}

fn find_program() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .chain(["/usr/bin".into(), "/usr/local/bin".into()])
        .map(|dir| dir.join("tesseract"))
        .find(|candidate| is_executable(candidate))
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

pub(super) fn status() -> OcrStatus {
    let probe = probe();
    match (probe.program, probe.languages) {
        (None, _) => OcrStatus::unavailable(ENGINE, MISSING),
        (Some(_), None) => OcrStatus::unavailable(
            ENGINE,
            "Tesseract has no language installed. Install the language package for English \
             (tesseract-ocr-eng) or your language.",
        ),
        (Some(_), Some(_)) => OcrStatus::available(ENGINE),
    }
}

/// What to recognise.
#[derive(Clone, Copy)]
pub(super) enum Input<'a> {
    File(&'a Path),
    Png(&'a [u8]),
}

pub(super) fn recognize(input: Input<'_>) -> Result<String> {
    let probe = probe();
    let (Some(program), Some(languages)) = (probe.program, probe.languages) else {
        return Err(Error::Unsupported(MISSING.into()));
    };
    let mut command = Command::new(&program);
    match input {
        Input::File(path) => command.arg(path),
        Input::Png(_) => command.arg("stdin"),
    };
    command
        .args(["stdout", "-l", &languages, "--psm", "3"])
        // One thread: recognition runs in the background and must not take every core.
        .env("OMP_THREAD_LIMIT", "1")
        .stdin(match input {
            Input::File(_) => Stdio::null(),
            Input::Png(_) => Stdio::piped(),
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let failed = |message: String| Error::launch("tesseract", message);
    let mut child = command
        .spawn()
        .map_err(|error| failed(format!("cannot run {}: {error}", program.display())))?;
    if let (Input::Png(png), Some(mut stdin)) = (input, child.stdin.take()) {
        // A broken pipe means Tesseract gave up on the image; its exit status says so.
        let _ = stdin.write_all(png);
    }
    let Some(stdout) = child.stdout.take() else {
        return Err(failed("no output".into()));
    };
    let reader = std::thread::Builder::new()
        .name("tesseract-output".into())
        .spawn(move || {
            let mut text = Vec::new();
            let _ = stdout.take(MAX_OUTPUT).read_to_end(&mut text);
            text
        })
        .map_err(|error| failed(error.to_string()))?;
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|error| failed(error.to_string()))?
        {
            break status;
        }
        if started.elapsed() > TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(failed(format!("stopped after {} s", TIMEOUT.as_secs())));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let text = reader.join().unwrap_or_default();
    if !status.success() {
        return Err(failed(format!("the image could not be read ({status})")));
    }
    Ok(String::from_utf8_lossy(&text).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PNG with "HELLO 42" in black on white, drawn without fonts: 5×7 dot letters.
    fn text_png() -> Vec<u8> {
        crate::ocr::test_image::png("HELLO 42")
    }

    #[test]
    fn recognises_text_when_tesseract_is_installed() {
        if !status().available {
            eprintln!("Tesseract is not installed; skipping");
            return;
        }
        let text = recognize(Input::Png(&text_png())).expect("recognise");
        assert!(text.contains("HELLO"), "{text:?}");
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("shot.png");
        std::fs::write(&path, text_png()).expect("write");
        let text = recognize(Input::File(&path)).expect("recognise");
        assert!(text.contains("42"), "{text:?}");
        assert!(recognize(Input::Png(b"not an image")).is_err());
    }
}
