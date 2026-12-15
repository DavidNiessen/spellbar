//! macOS: recently used files from the metadata index, through `mdfind`.
//!
//! The query asks for items in the home folder with a `kMDItemLastUsedDate` in the last
//! [`super::MACOS_DAYS`] days that are not applications, and `-attr` makes `mdfind` print
//! the date after each path:
//!
//! ```text
//! /Users/me/Documents/Report.pdf   kMDItemLastUsedDate = 2026-12-10 14:03:11 +0000
//! ```

use std::path::PathBuf;
#[cfg(target_os = "macos")]
use std::time::{Duration, Instant};

use super::RecentFile;

/// The attribute that holds the last use.
const ATTRIBUTE: &str = "kMDItemLastUsedDate";

/// How long `mdfind` may take before it is stopped. It answers from the index, normally in
/// well under a second.
#[cfg(target_os = "macos")]
const TIMEOUT: Duration = Duration::from_secs(10);

/// `~/Library/Application Support/com.apple.sharedfilelist`, which the system rewrites when
/// an application opens a document.
#[cfg(target_os = "macos")]
pub(super) fn shared_file_lists() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty())?;
    let path = PathBuf::from(home).join("Library/Application Support/com.apple.sharedfilelist");
    path.is_dir().then_some(path)
}

/// The metadata query.
fn query(days: u32) -> String {
    format!(
        "{ATTRIBUTE} >= $time.today(-{days}) && kMDItemContentType != \
         \"com.apple.application-bundle\""
    )
}

#[cfg(target_os = "macos")]
pub(super) fn read() -> crate::Result<Vec<RecentFile>> {
    use std::io::Read as _;
    use std::process::{Command, Stdio};

    use crate::Error;

    let home = std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .ok_or_else(|| Error::unsupported("recent files without a home folder"))?;
    let mut child = Command::new("/usr/bin/mdfind")
        .arg("-onlyin")
        .arg(&home)
        .arg("-attr")
        .arg(ATTRIBUTE)
        .arg(query(super::MACOS_DAYS))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| Error::launch("mdfind", err))?;
    // Read on another thread, so a full pipe cannot block `mdfind` while this one waits.
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| Error::launch("mdfind", "no output pipe"))?;
    let reader = std::thread::spawn(move || {
        let mut output = Vec::new();
        stdout.read_to_end(&mut output).map(|_| output)
    });
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < TIMEOUT => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Error::launch("mdfind", "took too long"));
            }
            Err(err) => return Err(Error::launch("mdfind", err)),
        }
    }
    let output = reader
        .join()
        .map_err(|_| Error::launch("mdfind", "output reader panicked"))?
        .map_err(|err| Error::launch("mdfind", err))?;
    Ok(parse(&String::from_utf8_lossy(&output)))
}

/// Reads `mdfind -attr` output. Lines without a date (`(null)`) or a valid path are
/// skipped; application bundles that slip through are too.
pub(super) fn parse(output: &str) -> Vec<RecentFile> {
    let separator = format!("   {ATTRIBUTE} = ");
    output
        .lines()
        .filter_map(|line| {
            let (path, date) = line.rsplit_once(&separator)?;
            let path = PathBuf::from(path);
            if !path.is_absolute() || path.extension().is_some_and(|e| e == "app") {
                return None;
            }
            Some(RecentFile {
                path,
                used_at: parse_date(date)?,
                mime_type: None,
                applications: Vec::new(),
            })
        })
        .collect()
}

/// `2026-12-10 14:03:11 +0000` in Unix milliseconds.
fn parse_date(text: &str) -> Option<i64> {
    let time = jiff::fmt::strtime::parse("%Y-%m-%d %H:%M:%S %z", text.trim()).ok()?;
    Some(time.to_timestamp().ok()?.as_millisecond())
}

#[cfg(test)]
mod tests {
    use super::*;

    // The paths are macOS ones, which are absolute only where paths start at `/`.
    #[cfg(unix)]
    #[test]
    fn reads_paths_and_dates() {
        let output = "\
/Users/me/Documents/Q4 Report.pdf   kMDItemLastUsedDate = 2026-12-10 14:03:11 +0000
/Users/me/Projects   kMDItemLastUsedDate = 2026-12-09 08:00:00 +0100
/Users/me/Applications/Tool.app   kMDItemLastUsedDate = 2026-12-10 14:03:11 +0000
/Users/me/never.txt   kMDItemLastUsedDate = (null)
relative.txt   kMDItemLastUsedDate = 2026-12-10 14:03:11 +0000
garbage
";
        let files = parse(output);
        assert_eq!(files.len(), 2);
        assert_eq!(
            files[0].path,
            PathBuf::from("/Users/me/Documents/Q4 Report.pdf")
        );
        assert_eq!(
            files[0].used_at,
            "2026-12-10T14:03:11Z"
                .parse::<jiff::Timestamp>()
                .expect("valid")
                .as_millisecond()
        );
        assert_eq!(
            files[1].used_at,
            "2026-12-09T07:00:00Z"
                .parse::<jiff::Timestamp>()
                .expect("valid")
                .as_millisecond()
        );
    }

    #[test]
    fn the_query_leaves_out_applications() {
        assert_eq!(
            query(7),
            "kMDItemLastUsedDate >= $time.today(-7) && kMDItemContentType != \
             \"com.apple.application-bundle\""
        );
    }
}
