//! LocalSearch, the file indexer of GNOME and other desktops (called Tracker before version
//! 3.8), over the session bus.
//!
//! The miner serves its database as a SPARQL endpoint: `org.freedesktop.LocalSearch3`, or
//! `org.freedesktop.Tracker3.Miner.Files` for older versions, each at
//! `/org/freedesktop/Tracker3/Endpoint`. Both names are D-Bus activatable, so the bus starts
//! the miner when it is installed and not running. The query goes out with a pipe whose write
//! end the endpoint fills with the rows ([`super::sparql::parse_cursor`]) after it answered.

use std::collections::HashMap;
use std::io::Read as _;
use std::time::{Duration, SystemTime};

use zbus::blocking::Connection;
use zbus::blocking::connection::Builder;
use zbus::blocking::fdo::DBusProxy;
use zbus::zvariant::{Fd, Value};

use super::sparql::{self, Sparql};
use super::{Availability, Cancel, ContentIndex, ContentMatch, ContentQuery};
use crate::{Error, Result};

/// The bus names of the miner's endpoint, newest first.
const SERVICES: [&str; 2] = [
    "org.freedesktop.LocalSearch3",
    "org.freedesktop.Tracker3.Miner.Files",
];
const PATH: &str = "/org/freedesktop/Tracker3/Endpoint";
const INTERFACE: &str = "org.freedesktop.Tracker3.Endpoint";
/// How long a query may take: an activated miner opens its database first.
const TIMEOUT: Duration = Duration::from_secs(10);
/// Most bytes of results read; far more than the most results asked for need.
const MAX_BYTES: usize = 8 * 1024 * 1024;

/// LocalSearch's endpoint.
#[derive(Debug, Default)]
pub(super) struct LocalSearch {
    /// The session bus, once connected.
    connection: std::sync::Mutex<Option<Connection>>,
}

impl LocalSearch {
    pub(super) fn new() -> Self {
        Self::default()
    }

    fn connection(&self) -> Result<Connection> {
        let mut slot = self
            .connection
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(connection) = slot.as_ref() {
            return Ok(connection.clone());
        }
        let connection = Builder::session()
            .and_then(|builder| builder.method_timeout(TIMEOUT).build())
            .map_err(|error| bus_error(&error))?;
        *slot = Some(connection.clone());
        Ok(connection)
    }

    /// The bus name of the endpoint, `None` when neither is running or activatable.
    fn service(connection: &Connection) -> Result<Option<&'static str>> {
        let bus = DBusProxy::new(connection).map_err(|error| bus_error(&error))?;
        let mut names: Vec<String> = bus
            .list_names()
            .map_err(|error| bus_error(&error.into()))?
            .into_iter()
            .map(|name| name.to_string())
            .collect();
        names.extend(
            bus.list_activatable_names()
                .unwrap_or_default()
                .into_iter()
                .map(|name| name.to_string()),
        );
        Ok(SERVICES
            .into_iter()
            .find(|service| names.iter().any(|name| name == service)))
    }

    fn run(&self, service: &str, query: &Sparql, cancel: &Cancel) -> Result<Vec<u8>> {
        let connection = self.connection()?;
        let (mut reader, writer) = std::io::pipe().map_err(|error| Error::Os {
            api: "pipe",
            message: error.to_string(),
        })?;
        // The endpoint may write before it answers, more than a pipe holds, so the reading
        // starts first.
        let cancel_reader = cancel.clone();
        let reading = std::thread::Builder::new()
            .name("content-search-read".into())
            .spawn(move || {
                let mut out = Vec::new();
                let mut chunk = [0_u8; 16 * 1024];
                loop {
                    if cancel_reader.is_cancelled() {
                        // Closing the pipe stops the endpoint.
                        return Vec::new();
                    }
                    match reader.read(&mut chunk) {
                        Ok(0) | Err(_) => return out,
                        Ok(read) => {
                            out.extend_from_slice(&chunk[..read]);
                            if out.len() > MAX_BYTES {
                                return out;
                            }
                        }
                    }
                }
            })
            .map_err(|error| Error::Os {
                api: "thread",
                message: error.to_string(),
            })?;
        let arguments: HashMap<&str, Value<'_>> = query
            .arguments
            .iter()
            .map(|(name, value)| (name.as_str(), Value::from(value.as_str())))
            .collect();
        let reply = connection.call_method(
            Some(service),
            PATH,
            Some(INTERFACE),
            "Query",
            &(query.text.as_str(), Fd::from(&writer), arguments),
        );
        // The endpoint has its own copy now; closing ours lets the reader see the end.
        drop(writer);
        let reply = reply.map_err(|error| bus_error(&error))?;
        let _columns: Vec<String> = reply
            .body()
            .deserialize()
            .map_err(|error| bus_error(&error))?;
        reading.join().map_err(|_| Error::Os {
            api: "LocalSearch",
            message: "reading the results failed".into(),
        })
    }
}

impl ContentIndex for LocalSearch {
    fn name(&self) -> &'static str {
        "LocalSearch"
    }

    fn availability(&self) -> Availability {
        let found = self
            .connection()
            .and_then(|connection| Self::service(&connection));
        match found {
            Ok(Some(_)) => Availability::Available,
            Ok(None) => Availability::Unavailable(
                "Searching file contents needs LocalSearch (also called Tracker), the file \
                 indexer of GNOME. Install the localsearch or tracker-miner-fs package."
                    .into(),
            ),
            Err(error) => Availability::Unavailable(format!(
                "LocalSearch cannot be reached over the session bus: {error}"
            )),
        }
    }

    fn search(&self, query: &ContentQuery, cancel: &Cancel) -> Result<Vec<ContentMatch>> {
        let Some(sparql) = sparql::query(query, &super::default_folders(query)) else {
            return Ok(Vec::new());
        };
        let connection = self.connection()?;
        let service = Self::service(&connection)?
            .ok_or_else(|| Error::Unsupported("LocalSearch is not installed".into()))?;
        if cancel.is_cancelled() {
            return Ok(Vec::new());
        }
        let bytes = self.run(service, &sparql, cancel)?;
        if cancel.is_cancelled() {
            return Ok(Vec::new());
        }
        let rows = sparql::parse_cursor(&bytes).map_err(|message| Error::Os {
            api: "LocalSearch",
            message,
        })?;
        Ok(matches(rows))
    }
}

/// The matches in the rows of [`sparql::query`]: URL, modification time, snippet. Each file
/// once, in the order of the rows.
pub(super) fn matches(rows: Vec<Vec<Option<String>>>) -> Vec<ContentMatch> {
    let mut seen = std::collections::HashSet::new();
    rows.into_iter()
        .filter_map(|row| {
            let mut values = row.into_iter();
            let path = sparql::path_from_url(&values.next()??)?;
            let modified = values.next().flatten().and_then(|text| parse_time(&text));
            let snippet = values
                .next()
                .flatten()
                .and_then(|text| sparql::snippet(&text));
            seen.insert(path.clone()).then_some(ContentMatch {
                path,
                modified,
                snippet,
                recognized: false,
            })
        })
        .collect()
}

/// An `xsd:dateTime` as the miner writes it.
fn parse_time(text: &str) -> Option<SystemTime> {
    let millis = text.parse::<jiff::Timestamp>().ok()?.as_millisecond();
    let since = Duration::from_millis(millis.unsigned_abs());
    if millis >= 0 {
        SystemTime::UNIX_EPOCH.checked_add(since)
    } else {
        SystemTime::UNIX_EPOCH.checked_sub(since)
    }
}

fn bus_error(error: &zbus::Error) -> Error {
    Error::Os {
        api: "D-Bus",
        message: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;

    #[test]
    fn rows_become_matches_once_per_file() {
        let row = |url: &str, modified: Option<&str>, snippet: Option<&str>| {
            vec![
                Some(url.to_owned()),
                modified.map(str::to_owned),
                snippet.map(str::to_owned),
            ]
        };
        let found = matches(vec![
            row(
                "file:///home/ada/a%20b.txt",
                Some("2026-12-01T10:00:00Z"),
                Some("the \u{E000}plan\u{E001}"),
            ),
            row("file:///home/ada/a%20b.txt", None, None),
            row("https://example.com", None, None),
            row("file:///home/ada/c.md", Some("not a time"), Some("")),
        ]);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].path, Path::new("/home/ada/a b.txt"));
        let expected = "2026-12-01T10:00:00Z"
            .parse::<jiff::Timestamp>()
            .expect("a timestamp")
            .as_second();
        let modified = found[0]
            .modified
            .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map(|since| since.as_secs());
        assert_eq!(modified, u64::try_from(expected).ok());
        assert_eq!(
            found[0]
                .snippet
                .as_ref()
                .map(|snippet| snippet.text.as_str()),
            Some("the plan")
        );
        assert_eq!(found[1].modified, None);
        assert_eq!(found[1].snippet, None);
    }

    /// Searches a running LocalSearch for `SPELLBAR_CONTENT_QUERY` (a private session bus with
    /// the miner, see the architecture document) and prints what it finds.
    #[test]
    #[ignore = "needs LocalSearch on the session bus"]
    fn searches_a_running_miner() {
        let text = std::env::var("SPELLBAR_CONTENT_QUERY").unwrap_or_else(|_| "marmalade".into());
        let index = LocalSearch::new();
        assert_eq!(index.availability(), Availability::Available);
        let query = ContentQuery {
            folders: std::env::var_os("SPELLBAR_CONTENT_FOLDER")
                .map(PathBuf::from)
                .into_iter()
                .collect(),
            ..ContentQuery::words(&text, 20)
        };
        let found = index
            .search(&query, &Cancel::new())
            .expect("LocalSearch answers");
        for found in &found {
            println!("{found:?}");
        }
        assert!(!found.is_empty());
    }
}
