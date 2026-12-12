//! Reading browser databases. Browsers keep them open and locked while they run, so a copy
//! is read, with its write-ahead log, and deleted afterwards.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rusqlite::{Connection, OpenFlags, Row};

/// Makes the names of copies unique within the process.
static COPIES: AtomicU64 = AtomicU64::new(0);

/// A copy of a database in the temporary folder, deleted when dropped.
struct Copy {
    folder: PathBuf,
}

impl Drop for Copy {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.folder) {
            log::debug!("could not delete {}: {error}", self.folder.display());
        }
    }
}

/// Runs `sql`, with `limit` as its parameter, on a copy of the database at `path`.
pub(crate) fn query_copy<T>(
    path: &Path,
    sql: &str,
    limit: u32,
    read: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>, String> {
    if !path.is_file() {
        return Err(format!("{} does not exist", path.display()));
    }
    let folder = std::env::temp_dir().join(format!(
        "spellbar-browser-{}-{}",
        std::process::id(),
        COPIES.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let copy = Copy { folder };
    let name = path
        .file_name()
        .ok_or_else(|| format!("{} is not a file", path.display()))?;
    let target = copy.folder.join(name);
    std::fs::copy(path, &target).map_err(|error| format!("{}: {error}", path.display()))?;
    // Recent changes may still be in the write-ahead log.
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    let wal = PathBuf::from(wal);
    if wal.is_file() {
        let mut wal_copy = target.as_os_str().to_owned();
        wal_copy.push("-wal");
        std::fs::copy(&wal, PathBuf::from(wal_copy)).map_err(|error| error.to_string())?;
    }
    // Read-write so that SQLite can apply the log to the copy; the original is never opened.
    let connection = Connection::open_with_flags(
        &target,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| error.to_string())?;
    let mut statement = connection.prepare(sql).map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([limit], read)
        .map_err(|error| error.to_string())?
        .filter_map(Result::ok)
        .collect();
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The copies of the database named `name` in the temporary folder.
    fn copies(name: &str) -> usize {
        std::fs::read_dir(std::env::temp_dir())
            .expect("temp")
            .flatten()
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("spellbar-browser-")
            })
            .filter(|entry| entry.path().join(name).is_file())
            .count()
    }

    #[test]
    fn reads_a_copy_and_deletes_it() {
        let dir = tempfile::tempdir().expect("dir");
        // A name no other test uses, as tests copy databases at the same time.
        let name = format!("copy-test-{}.sqlite", std::process::id());
        let path = dir.path().join(&name);
        let connection = Connection::open(&path).expect("db");
        connection
            .execute_batch("CREATE TABLE t (n INTEGER); INSERT INTO t VALUES (1), (2), (3);")
            .expect("fill");
        let mut seen = 0;
        let rows = query_copy(&path, "SELECT n FROM t LIMIT ?1", 2, |row| {
            seen = copies(&name);
            row.get::<_, i64>(0)
        })
        .expect("query");
        assert_eq!(rows, vec![1, 2]);
        assert_eq!(seen, 1);
        assert_eq!(copies(&name), 0);
        drop(connection);
    }
}
