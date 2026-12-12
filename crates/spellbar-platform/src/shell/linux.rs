use std::fmt::Write as _;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use crate::Result;
use crate::process::spawn_helper;

pub(super) fn open_url(url: &str) -> Result<()> {
    // `validate_url` guarantees a scheme, so the argument can't be mistaken for an option.
    spawn_helper("xdg-open", &[url.as_ref()])
}

pub(super) fn open_path(path: &Path) -> Result<()> {
    // The path is absolute, so it can't be mistaken for an option either.
    spawn_helper("xdg-open", &[path.as_os_str()])
}

pub(super) fn reveal(path: &Path) -> Result<()> {
    match show_items(path) {
        Ok(()) => Ok(()),
        Err(err) => {
            log::debug!("FileManager1.ShowItems failed, opening the folder instead: {err}");
            let folder = path.parent().unwrap_or(path);
            spawn_helper("xdg-open", &[folder.as_os_str()])
        }
    }
}

fn show_items(path: &Path) -> zbus::Result<()> {
    let connection = zbus::blocking::Connection::session()?;
    connection.call_method(
        Some("org.freedesktop.FileManager1"),
        "/org/freedesktop/FileManager1",
        Some("org.freedesktop.FileManager1"),
        "ShowItems",
        &(vec![file_uri(path)], ""),
    )?;
    Ok(())
}

/// Builds a `file://` URI, percent-encoding every byte outside the unreserved set and `/`.
pub(crate) fn file_uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            let _ = write!(uri, "%{byte:02X}");
        }
    }
    uri
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_file_uris() {
        let cases = [
            ("/home/user/file.txt", "file:///home/user/file.txt"),
            (
                "/tmp/with space/ä#?%",
                "file:///tmp/with%20space/%C3%A4%23%3F%25",
            ),
        ];
        for (path, expected) in cases {
            assert_eq!(file_uri(Path::new(path)), expected);
        }
    }
}
