//! Starting helper programs and applications detached from Spellbar (Unix).

use std::ffi::OsStr;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use crate::{Error, Result};

/// Variables that describe Spellbar's own launch context and must not leak into applications it
/// starts: a stale startup notification ID would make the new app steal or lose focus.
const SCRUBBED_ENV: &[&str] = &["DESKTOP_STARTUP_ID", "XDG_ACTIVATION_TOKEN"];

/// A command to start detached from Spellbar.
#[derive(Debug, Clone, Default)]
pub(crate) struct Detached<'a> {
    /// Program and arguments. Must not be empty.
    pub argv: &'a [String],
    /// Extra environment variables.
    pub env: &'a [(String, String)],
    /// Working directory; ignored if it is not a directory.
    pub working_dir: Option<&'a Path>,
}

/// Spawns a process that outlives Spellbar and does not share its terminal or standard streams.
///
/// The child gets its own process group, so signals sent to Spellbar's group (such as Ctrl+C in a
/// development terminal) do not reach it, and `/dev/null` for stdio. A small thread waits for it
/// so that it never lingers as a zombie. This is lighter than a double fork and keeps `exec`
/// errors (such as a missing program) visible to the caller.
pub(crate) fn spawn_detached(command: &Detached<'_>, target: &str) -> Result<()> {
    let Some((program, args)) = command.argv.split_first() else {
        return Err(Error::launch(target, "empty command line"));
    };
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    for key in SCRUBBED_ENV {
        cmd.env_remove(key);
    }
    for (key, value) in command.env {
        cmd.env(key, value);
    }
    if let Some(dir) = command.working_dir.filter(|dir| dir.is_dir()) {
        cmd.current_dir(dir);
    }
    let child = cmd
        .spawn()
        .map_err(|err| Error::launch(target, format!("cannot run {program}: {err}")))?;
    reap(child);
    Ok(())
}

/// Runs a helper program detached, with no extra environment.
pub(crate) fn spawn_helper(program: &str, args: &[&OsStr]) -> Result<()> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    let child = cmd.spawn().map_err(|err| Error::helper(program, &err))?;
    reap(child);
    Ok(())
}

/// Waits for a child on a small background thread so it does not become a zombie.
fn reap(mut child: Child) {
    let spawned = std::thread::Builder::new()
        .name("spellbar-reaper".into())
        .stack_size(64 * 1024)
        .spawn(move || {
            let _ = child.wait();
        });
    if let Err(err) = spawned {
        log::warn!("cannot start reaper thread, the child may remain a zombie: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_missing_programs() {
        let argv = vec!["/nonexistent/spellbar-test-program".to_owned()];
        let err = spawn_detached(
            &Detached {
                argv: &argv,
                ..Detached::default()
            },
            "Test",
        )
        .expect_err("must fail");
        assert!(matches!(err, Error::Launch { .. }), "{err}");
    }

    #[test]
    fn missing_helpers_are_named_with_the_detail() {
        let err = spawn_helper("spellbar-no-such-helper", &[]).expect_err("must fail");
        assert!(matches!(err, Error::MissingProgram { .. }), "{err:?}");
        let text = err.to_string();
        assert!(
            text.starts_with(
                "Spellbar needs spellbar-no-such-helper for this, and it isn't installed. ("
            ),
            "{text}"
        );
        let xdg = Error::MissingProgram {
            program: "xdg-open".into(),
            detail: "No such file or directory (os error 2)".into(),
        };
        assert_eq!(
            xdg.to_string(),
            "Spellbar needs xdg-open for this, and it isn't installed. Install the xdg-utils \
             package, then try again. (No such file or directory (os error 2))"
        );
    }

    #[test]
    fn rejects_empty_command() {
        let err = spawn_detached(&Detached::default(), "Test").expect_err("must fail");
        assert!(err.to_string().contains("empty"), "{err}");
    }

    #[test]
    fn passes_arguments_environment_and_working_dir() {
        let dir = tempfile::tempdir().expect("tempdir");
        let out = dir.path().join("out.txt");
        let script = format!(
            "printf '%s|%s|%s' \"$1\" \"$SPELLBAR_TEST\" \"$PWD\" > '{}'",
            out.display()
        );
        let argv = vec![
            "sh".into(),
            "-c".into(),
            script,
            "sh".into(),
            "arg one".into(),
        ];
        let env = vec![("SPELLBAR_TEST".to_owned(), "value".to_owned())];
        spawn_detached(
            &Detached {
                argv: &argv,
                env: &env,
                working_dir: Some(dir.path()),
            },
            "Test",
        )
        .expect("spawn");
        let expected = format!("arg one|value|{}", dir.path().display());
        for _ in 0..100 {
            if std::fs::read_to_string(&out).is_ok_and(|text| text == expected) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!(
            "child did not write {expected:?}: {:?}",
            std::fs::read_to_string(&out)
        );
    }
}
