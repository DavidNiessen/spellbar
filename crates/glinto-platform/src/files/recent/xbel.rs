//! The freedesktop recent files list: `recently-used.xbel`, an XBEL bookmark file.
//!
//! ```xml
//! <xbel version="1.0"
//!       xmlns:bookmark="http://www.freedesktop.org/standards/desktop-bookmarks"
//!       xmlns:mime="http://www.freedesktop.org/standards/shared-mime-info">
//!   <bookmark href="file:///home/me/Notes%202026.txt" added="…" modified="…" visited="…">
//!     <info><metadata owner="http://freedesktop.org">
//!       <mime:mime-type type="text/plain"/>
//!       <bookmark:applications>
//!         <bookmark:application name="Text Editor" exec="…" modified="…" count="2"/>
//!       </bookmark:applications>
//!     </metadata></info>
//!   </bookmark>
//! </xbel>
//! ```
//!
//! Only local `file:` bookmarks are read. Times are RFC 3339; an entry's last use is the
//! newest of its `modified` and `visited` times and those of its applications.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

use super::RecentFile;

/// The list's file name inside the user's data folder.
pub(super) const FILE_NAME: &str = "recently-used.xbel";

/// `$XDG_DATA_HOME/recently-used.xbel`, by default `~/.local/share/recently-used.xbel`.
pub(super) fn path() -> Option<PathBuf> {
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|home| !home.is_empty())
                .map(|home| PathBuf::from(home).join(".local/share"))
        })?;
    Some(data_home.join(FILE_NAME))
}

/// The bookmark being read.
struct Bookmark {
    path: PathBuf,
    used_at: i64,
    mime_type: Option<String>,
    /// Application names with the time each last opened the file.
    applications: Vec<(String, i64)>,
}

/// Reads the list. Entries are returned as found, missing files and duplicates included.
pub(super) fn parse(text: &str) -> Result<Vec<RecentFile>, String> {
    let mut reader = Reader::from_str(text);
    reader.config_mut().trim_text(true);
    let mut files = Vec::new();
    let mut current: Option<Bookmark> = None;
    loop {
        let event = reader
            .read_event()
            .map_err(|err| format!("at byte {}: {err}", reader.error_position()))?;
        match event {
            Event::Start(ref element) | Event::Empty(ref element)
                if element.local_name().as_ref() == "bookmark" && current.is_none() =>
            {
                let bookmark = start_bookmark(element);
                if matches!(event, Event::Empty(_)) {
                    files.extend(bookmark.map(finish_bookmark));
                } else {
                    // A bookmark that is not a local file is still read to its end, so its
                    // children are not taken for the next one's.
                    current = Some(bookmark.unwrap_or(Bookmark {
                        path: PathBuf::new(),
                        used_at: i64::MIN,
                        mime_type: None,
                        applications: Vec::new(),
                    }));
                }
            }
            Event::Start(element) | Event::Empty(element) => {
                if let Some(bookmark) = current.as_mut() {
                    read_child(&element, bookmark);
                }
            }
            Event::End(element) if element.local_name().as_ref() == "bookmark" => {
                if let Some(bookmark) = current.take()
                    && !bookmark.path.as_os_str().is_empty()
                {
                    files.push(finish_bookmark(bookmark));
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(files)
}

fn start_bookmark(element: &BytesStart<'_>) -> Option<Bookmark> {
    let mut path = None;
    let mut used_at = i64::MIN;
    for (key, value) in attributes(element) {
        match key.as_str() {
            "href" => path = file_path(&value),
            "modified" | "visited" | "added" => used_at = used_at.max(timestamp(&value)),
            _ => {}
        }
    }
    Some(Bookmark {
        path: path?,
        used_at,
        mime_type: None,
        applications: Vec::new(),
    })
}

fn read_child(element: &BytesStart<'_>, bookmark: &mut Bookmark) {
    match element.local_name().as_ref() {
        "mime-type" => {
            bookmark.mime_type = attributes(element)
                .into_iter()
                .find(|(key, _)| key == "type")
                .map(|(_, value)| value)
                .filter(|value| value.contains('/'));
        }
        "application" => {
            let mut name = None;
            let mut modified = i64::MIN;
            for (key, value) in attributes(element) {
                match key.as_str() {
                    "name" => name = Some(value),
                    "modified" => modified = timestamp(&value),
                    _ => {}
                }
            }
            if let Some(name) = name.filter(|name| !name.trim().is_empty()) {
                bookmark.used_at = bookmark.used_at.max(modified);
                bookmark.applications.push((name, modified));
            }
        }
        _ => {}
    }
}

fn finish_bookmark(mut bookmark: Bookmark) -> RecentFile {
    bookmark
        .applications
        .sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    RecentFile {
        path: bookmark.path,
        used_at: bookmark.used_at.max(0),
        mime_type: bookmark.mime_type,
        applications: bookmark
            .applications
            .into_iter()
            .map(|(name, _)| name)
            .collect(),
    }
}

/// The element's attributes as qualified names and unescaped values. Malformed ones are
/// skipped.
fn attributes(element: &BytesStart<'_>) -> Vec<(String, String)> {
    element
        .attributes()
        .flatten()
        .filter_map(|attribute| {
            let value = attribute
                .normalized_value(XmlVersion::Implicit1_0)
                .ok()?
                .into_owned();
            Some((attribute.key.as_ref().to_owned(), value))
        })
        .collect()
}

/// An RFC 3339 time in Unix milliseconds; `i64::MIN` when it does not parse.
fn timestamp(value: &str) -> i64 {
    value
        .trim()
        .parse::<jiff::Timestamp>()
        .map_or(i64::MIN, jiff::Timestamp::as_millisecond)
}

/// The local path of a `file:` URI: `file:///path` or `file://localhost/path`, with
/// percent-escapes decoded to bytes. Other hosts and schemes are not local files.
fn file_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path = if rest.starts_with('/') {
        rest
    } else {
        rest.strip_prefix("localhost")
            .filter(|path| path.starts_with('/'))?
    };
    // A query or fragment is not part of a file's path.
    let path = path.split(['?', '#']).next().unwrap_or(path);
    let bytes = percent_decode(path)?;
    (bytes.len() > 1).then(|| PathBuf::from(OsString::from_vec(bytes)))
}

/// Decodes `%XX` escapes to bytes. Returns `None` for malformed escapes or a NUL byte.
fn percent_decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    (!out.contains(&0)).then_some(out)
}

#[cfg(test)]
mod tests {
    use std::os::unix::ffi::OsStrExt;

    use super::*;

    const FIXTURE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<xbel version="1.0"
      xmlns:bookmark="http://www.freedesktop.org/standards/desktop-bookmarks"
      xmlns:mime="http://www.freedesktop.org/standards/shared-mime-info"
>
  <bookmark href="file:///home/me/Notes%202026%20%C3%A4.txt" added="2026-12-01T09:00:00.000000Z" modified="2026-12-01T09:00:00.000000Z" visited="2026-12-02T10:30:00.500000Z">
    <info>
      <metadata owner="http://freedesktop.org">
        <mime:mime-type type="text/plain"/>
        <bookmark:groups>
          <bookmark:group>Text Editor</bookmark:group>
        </bookmark:groups>
        <bookmark:applications>
          <bookmark:application name="Text Editor" exec="&apos;text-editor %u&apos;" modified="2026-12-03T08:00:00Z" count="3"/>
          <bookmark:application name="Viewer &amp; Co" exec="&apos;viewer %u&apos;" modified="2026-12-04T08:00:00Z" count="1"/>
        </bookmark:applications>
      </metadata>
    </info>
  </bookmark>
  <bookmark href="sftp://server/home/me/remote.txt" added="2026-12-05T09:00:00Z" modified="2026-12-05T09:00:00Z" visited="2026-12-05T09:00:00Z">
    <info>
      <metadata owner="http://freedesktop.org">
        <mime:mime-type type="text/x-remote"/>
        <bookmark:applications>
          <bookmark:application name="Remote" exec="remote" modified="2026-12-09T08:00:00Z" count="1"/>
        </bookmark:applications>
      </metadata>
    </info>
  </bookmark>
  <bookmark href="file://localhost/home/me/Pictures" added="2026-11-01T09:00:00Z" modified="2026-11-01T09:00:00Z" visited="garbage">
    <info>
      <metadata owner="http://freedesktop.org">
        <mime:mime-type type="inode/directory"/>
      </metadata>
    </info>
  </bookmark>
  <bookmark href="file://otherhost/srv/share.txt" added="2026-11-01T09:00:00Z"/>
  <bookmark href="file:///tmp/bad%zzescape" added="2026-11-01T09:00:00Z"/>
  <bookmark href="file:///home/me/Notes%202026%20%C3%A4.txt" added="2026-10-01T09:00:00Z" modified="2026-10-01T09:00:00Z"/>
  <bookmark href="file:///home/me/raw%FF.bin" modified="2026-09-01T00:00:00Z"/>
</xbel>
"#;

    fn ms(text: &str) -> i64 {
        text.parse::<jiff::Timestamp>()
            .expect("valid time")
            .as_millisecond()
    }

    #[test]
    fn reads_local_files_with_their_last_use() {
        let files = parse(FIXTURE).expect("parses");
        let paths: Vec<_> = files.iter().map(|f| f.path.clone()).collect();
        assert_eq!(
            paths,
            [
                PathBuf::from("/home/me/Notes 2026 ä.txt"),
                PathBuf::from("/home/me/Pictures"),
                PathBuf::from("/home/me/Notes 2026 ä.txt"),
                PathBuf::from(OsString::from_vec(b"/home/me/raw\xFF.bin".to_vec())),
            ]
        );
        let notes = &files[0];
        assert_eq!(notes.used_at, ms("2026-12-04T08:00:00Z"));
        assert_eq!(notes.mime_type.as_deref(), Some("text/plain"));
        assert_eq!(notes.applications, ["Viewer & Co", "Text Editor"]);

        let pictures = &files[1];
        assert_eq!(pictures.used_at, ms("2026-11-01T09:00:00Z"));
        assert_eq!(pictures.mime_type.as_deref(), Some("inode/directory"));
        assert!(pictures.applications.is_empty());

        assert_eq!(files[3].used_at, ms("2026-09-01T00:00:00Z"));
        assert!(files[3].path.as_os_str().as_bytes().contains(&0xFF));
    }

    #[test]
    fn duplicates_and_missing_files_are_dropped_afterwards() {
        let files = parse(FIXTURE).expect("parses");
        let kept = super::super::finish(files, |path| !path.starts_with("/home/me/Pictures"), 10);
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0].path, PathBuf::from("/home/me/Notes 2026 ä.txt"));
        assert_eq!(kept[0].used_at, ms("2026-12-04T08:00:00Z"));
    }

    #[test]
    fn decodes_file_uris() {
        assert_eq!(file_path("file:///a/b%20c"), Some(PathBuf::from("/a/b c")));
        assert_eq!(
            file_path("file://localhost/a#frag"),
            Some(PathBuf::from("/a"))
        );
        assert_eq!(file_path("file:///a%2Fb"), Some(PathBuf::from("/a/b")));
        for uri in [
            "file://host/a",
            "http://x/a",
            "file:///a%2",
            "file:///a%00b",
            "file:///",
            "file://localhostx/a",
        ] {
            assert_eq!(file_path(uri), None, "{uri}");
        }
    }

    #[test]
    fn empty_and_malformed_lists() {
        assert!(parse("").expect("empty is fine").is_empty());
        assert!(
            parse(r#"<xbel version="1.0"></xbel>"#)
                .expect("parses")
                .is_empty()
        );
        assert!(parse(r#"<xbel><bookmark href="file:///a"></xbel>"#).is_err());
    }
}
