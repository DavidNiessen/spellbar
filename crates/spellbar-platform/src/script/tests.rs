#[cfg(unix)]
use std::ffi::OsStr;
#[cfg(unix)]
use std::io::Read as _;
#[cfg(unix)]
use std::time::{Duration, Instant};

use super::*;

#[cfg(unix)]
fn write_script(dir: &Path, name: &str, body: &str, executable: bool) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let path = dir.join(name);
    std::fs::write(&path, body).expect("written");
    let mode = if executable { 0o755 } else { 0o644 };
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("chmod");
    path
}

#[cfg(unix)]
fn read_all(process: &mut ScriptProcess) -> (String, String) {
    let mut stdout = String::new();
    let mut stderr = String::new();
    process
        .take_stdout()
        .expect("stdout")
        .read_to_string(&mut stdout)
        .expect("read");
    process
        .take_stderr()
        .expect("stderr")
        .read_to_string(&mut stderr)
        .expect("read");
    (stdout, stderr)
}

#[test]
fn missing_scripts_and_folders_are_reported() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("nope.sh");
    let error = spawn(&Launch {
        script: &missing,
        args: &[],
        working_dir: dir.path(),
        env: &[],
        stdin: false,
    })
    .expect_err("must fail");
    assert!(matches!(error, LaunchError::NotFound(_)), "{error}");

    let script = dir.path().join("a.sh");
    std::fs::write(&script, "#!/bin/sh\n").expect("written");
    let error = spawn(&Launch {
        script: &script,
        args: &[],
        working_dir: &dir.path().join("gone"),
        env: &[],
        stdin: false,
    })
    .expect_err("must fail");
    assert!(matches!(error, LaunchError::NoWorkingDir(_)), "{error}");
}

#[cfg(unix)]
#[test]
fn scripts_run_through_their_shebang_with_arguments_folder_and_environment() {
    let dir = tempfile::tempdir().expect("tempdir");
    let script = write_script(
        dir.path(),
        "hello.sh",
        "#!/bin/sh\nprintf '%s|%s|%s|%s' \"$1\" \"$2\" \"$SPELLBAR_TEST\" \"$PWD\"\necho oops >&2\nexit 3\n",
        true,
    );
    let args = vec!["one two".to_owned(), String::new()];
    let env = vec![("SPELLBAR_TEST".to_owned(), "value".to_owned())];
    let mut process = spawn(&Launch {
        script: &script,
        args: &args,
        working_dir: dir.path(),
        env: &env,
        stdin: false,
    })
    .expect("spawned");
    let (stdout, stderr) = read_all(&mut process);
    let status = process.wait().expect("waited");
    let folder = dir.path().canonicalize().expect("canonical");
    assert_eq!(stdout, format!("one two||value|{}", folder.display()));
    assert_eq!(stderr, "oops\n");
    assert_eq!(status.code(), Some(3));
    assert_eq!(exit_signal(&status), None);
}

#[cfg(unix)]
#[test]
fn scripts_without_the_executable_bit_are_refused_until_fixed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let script = write_script(dir.path(), "plain.sh", "#!/bin/sh\necho hi\n", false);
    assert!(!is_executable(&script));
    let launch = Launch {
        script: &script,
        args: &[],
        working_dir: dir.path(),
        env: &[],
        stdin: false,
    };
    let error = spawn(&launch).expect_err("must fail");
    assert!(matches!(error, LaunchError::NotExecutable(_)), "{error}");

    make_executable(&script).expect("fixed");
    assert!(is_executable(&script));
    let mut process = spawn(&launch).expect("spawned");
    assert_eq!(read_all(&mut process).0, "hi\n");
    assert!(process.wait().expect("waited").success());
}

#[cfg(unix)]
#[test]
fn make_executable_follows_read_permissions() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().expect("tempdir");
    let script = write_script(dir.path(), "private.sh", "", false);
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o640)).expect("chmod");
    make_executable(&script).expect("fixed");
    let mode = std::fs::metadata(&script)
        .expect("meta")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o750);
}

#[cfg(unix)]
#[test]
fn terminating_stops_the_script_and_what_it_started() {
    let dir = tempfile::tempdir().expect("tempdir");
    let marker = dir.path().join("child.pid");
    let script = write_script(
        dir.path(),
        "sleepy.sh",
        &format!(
            "#!/bin/sh\nsleep 30 &\necho $! > '{}'\nwait\n",
            marker.display()
        ),
        true,
    );
    let mut process = spawn(&Launch {
        script: &script,
        args: &[],
        working_dir: dir.path(),
        env: &[],
        stdin: false,
    })
    .expect("spawned");
    let started = Instant::now();
    let child_pid = loop {
        if let Some(pid) = std::fs::read_to_string(&marker)
            .ok()
            .and_then(|text| text.trim().parse::<libc::pid_t>().ok())
        {
            break pid;
        }
        assert!(started.elapsed() < Duration::from_secs(5), "never started");
        std::thread::sleep(Duration::from_millis(10));
    };
    process.handle().terminate();
    let status = process.wait().expect("waited");
    assert!(!status.success());
    assert_eq!(exit_signal(&status), Some(libc::SIGTERM));
    // The background `sleep` got the signal too.
    let gone = (0..200).any(|_| {
        // SAFETY: signal 0 only checks whether the process exists.
        let alive = unsafe { libc::kill(child_pid, 0) } == 0;
        if alive {
            std::thread::sleep(Duration::from_millis(10));
        }
        !alive
    });
    assert!(gone, "the script's child survived");
    // Once waited for, the handle sends nothing.
    process.handle().kill();
}

#[cfg(unix)]
#[test]
fn login_paths_come_first_without_duplicates() {
    let merged = unix::merge_paths(
        Some(OsStr::new("/opt/tools/bin:/usr/bin")),
        OsStr::new("/usr/bin:/bin"),
        &[PathBuf::from("/bin"), PathBuf::from("/usr/local/bin")],
    )
    .expect("joined");
    assert_eq!(merged, "/opt/tools/bin:/usr/bin:/bin:/usr/local/bin");
    let without_login = unix::merge_paths(None, OsStr::new("/usr/bin"), &[]).expect("joined");
    assert_eq!(without_login, "/usr/bin");
}

#[cfg(unix)]
#[test]
fn the_path_is_read_between_markers() {
    assert_eq!(
        unix::parse_marked(b"Welcome!\n__SPELLBAR_PATH__/a:/b__SPELLBAR_PATH__\n").as_deref(),
        Some(OsStr::new("/a:/b"))
    );
    assert_eq!(unix::parse_marked(b"no markers"), None);
    assert_eq!(
        unix::parse_marked(b"__SPELLBAR_PATH____SPELLBAR_PATH__"),
        None
    );
}

#[test]
fn programs_are_found_on_the_path() {
    let dir = tempfile::tempdir().expect("tempdir");
    let name = if cfg!(windows) { "tool.exe" } else { "tool" };
    let tool = dir.path().join(name);
    std::fs::write(&tool, "").expect("written");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let path = std::env::join_paths([Path::new("relative"), dir.path()]).expect("joined");
    assert_eq!(find_program("tool", &path), Some(tool));
    assert_eq!(find_program("other", &path), None);
}

#[cfg(unix)]
#[test]
fn unix_scripts_run_themselves() {
    let script = Path::new("/home/me/s.py");
    assert_eq!(
        interpreter(script).expect("runs"),
        vec![OsString::from("/home/me/s.py")]
    );
}

#[cfg(windows)]
#[test]
fn windows_picks_the_program_by_extension() {
    assert_eq!(
        interpreter(Path::new(r"C:\s\a.bat")).expect("runs"),
        vec![OsString::from(r"C:\s\a.bat")]
    );
    let powershell = interpreter(Path::new(r"C:\s\a.ps1")).expect("runs");
    assert_eq!(
        &powershell[1..5],
        ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]
    );
    assert!(matches!(
        interpreter(Path::new(r"C:\s\a.xyz")),
        Err(LaunchError::NoInterpreter { .. })
    ));
    assert!(matches!(
        interpreter(Path::new(r"C:\s\noext")),
        Err(LaunchError::NoInterpreter { .. })
    ));
}
