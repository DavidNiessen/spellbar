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
        "glinto-browser-{}-{}",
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
