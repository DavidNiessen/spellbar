//! Local state for Spellbar, kept in one SQLite file in the data folder.
//!
//! The store holds what Spellbar learns while it is used: frecency per query prefix (BAR-3),
//! global item usage for the "recent" section of the empty state (BAR-5), search history
//! (BAR-12), the last values of command arguments (BAR-6) and the clipboard history (CLIP-1,
//! CLIP-2), whose content is encrypted. Settings, aliases and favorites are configuration and
//! live in TOML files, not here.
//!
//! ```
//! use spellbar_store::{ManualClock, Store, StoreOptions};
//! use std::sync::Arc;
//!
//! let clock = Arc::new(ManualClock::new(0));
//! let store = Store::open_in_memory_with(StoreOptions::default(), clock.clone()).unwrap();
//! store.record_selection("term", "apps:terminal").unwrap();
//! let learned = store.frecency_for_query("te").unwrap();
//! assert_eq!(learned[0].item_id, "apps:terminal");
//! ```
//!
//! # Connection handling
//!
//! A [`Store`] is one SQLite connection behind an `Arc<Mutex<_>>`, so clones share it and it
//! can be used from any thread. A pool would not pay off: every operation is a handful of
//! indexed statements that finish in microseconds, writes happen only when the user picks a
//! result, and SQLite serialises writers anyway. Callers on the search path should still keep
//! hot data in memory (the search engine caches global usage) rather than query per keystroke
//! more than once.
//!
//! The database runs in WAL mode with `synchronous = NORMAL`: a crash can lose the last
//! selection but never corrupts the file, and readers in other processes (a future CLI) do not
//! block the app. Foreign keys are enforced, so deleting a row removes the rows that belong to
//! it.
//!
//! # Deleting
//!
//! When SQLite deletes a row it normally only marks the space as free, and the old bytes stay
//! in the file until something else is written over them. The store turns on
//! `secure_delete`, so deleted content is overwritten with zeros as part of the delete: what
//! the user removes (a history entry, a clipboard item) is gone from the database file, not
//! just hidden. Older copies of a page can remain in the write-ahead log until a checkpoint
//! has copied the change into the file and the log is written over, which is why content that
//! must never be readable (clipboard content) is also encrypted before it reaches SQLite. The cost is one extra page
//! write per freed page, which the store's small, infrequent writes do not notice.
//!
//! # Schema
//!
//! Migrations are forward only and tracked with the `user_version` pragma; see [`schema`].
//! Timestamps are Unix milliseconds (UTC).
//!
//! # Clipboard history
//!
//! [`Store::clipboard`] opens the history with a [`ClipboardKey`] that the app keeps in the
//! OS keychain; the store never sees the keychain and never writes the key. Each clip has
//! plaintext metadata for listing ([`ClipMeta`]: kind, times, copy count, pin, source app,
//! size, format names) and its content in one or more formats, each encrypted with
//! XChaCha20-Poly1305. Copied content is never written unencrypted, and the metadata holds
//! none of it; de-duplication compares keyed hashes. There is no text search in the store:
//! the app decrypts text into memory and searches it there.
//!
//! A key check value stored with the history detects a different key (for example after the
//! keychain entry was lost) and reports [`Error::ClipboardKeyMismatch`];
//! [`Store::reset_clipboard`] then deletes the unreadable history so it can start over.
//! Pinned clips are kept; the others are pruned by age and count ([`ClipboardOptions`]).
//!
//! # Frecency model
//!
//! Each selection adds 1 to a score that halves every [`StoreOptions::half_life`] (default
//! 7 days). The stored `score` is the decayed value as of `last_used`, so the current value is
//! one multiplication away and reads never scan history:
//!
//! ```text
//! score_now = score * 2^(-(now - last_used) / half_life)
//! ```
//!
//! A selection made with the query `"Term"` is recorded for every prefix of the normalised
//! query (`""`, `"t"`, `"te"`, `"ter"`, `"term"`), so typing `te` later finds it. Queries are
//! normalised by [`normalize_query`]: trimmed, lowercased, inner whitespace collapsed, and cut
//! to [`MAX_PREFIX_CHARS`] characters.

mod arguments;
mod clipboard;
mod clock;
mod context;
mod error;
mod frecency;
mod history;
mod rename;
pub mod schema;
mod usage;

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rusqlite::Connection;

pub use clipboard::{
    ClipKind, ClipMeta, ClipboardHistory, ClipboardKey, ClipboardOptions, MAX_FORMAT_NAME_BYTES,
    NewClip, TEXT_FORMAT,
};
pub use clock::{Clock, ManualClock, SystemClock};
pub use context::ContextEntry;
pub use error::{Error, Result};
pub use frecency::{
    FrecencyEntry, ItemUsage, MAX_PREFIX_CHARS, decay, normalize_query, query_prefixes,
};
pub use history::HistoryEntry;
pub use usage::{DataUsage, Usage};

/// Tunables of the store.
#[derive(Debug, Clone, PartialEq)]
pub struct StoreOptions {
    /// Time after which a selection counts half as much. Must be positive; zero is treated as
    /// one millisecond.
    pub half_life: Duration,
    /// Most search history entries kept. Older entries are deleted on insert.
    pub history_limit: usize,
}

impl Default for StoreOptions {
    fn default() -> Self {
        Self {
            half_life: Duration::from_hours(7 * 24),
            history_limit: 500,
        }
    }
}

impl StoreOptions {
    pub(crate) fn half_life_ms(&self) -> f64 {
        // Durations beyond i64 milliseconds are not meaningful half-lives.
        #[allow(clippy::cast_precision_loss)]
        let ms = self.half_life.as_millis().min(i64::MAX as u128) as f64;
        ms.max(1.0)
    }
}

/// Handle to the database. Cheap to clone; clones share one connection.
#[derive(Clone)]
pub struct Store {
    inner: Arc<Inner>,
}

struct Inner {
    conn: Mutex<Connection>,
    options: StoreOptions,
    clock: Arc<dyn Clock>,
    path: Option<PathBuf>,
}

impl fmt::Debug for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Store")
            .field("path", &self.inner.path)
            .field("options", &self.inner.options)
            .field("clock", &self.inner.clock)
            .finish_non_exhaustive()
    }
}

impl Store {
    /// Opens (creating if needed) the database at `path` with default options and the system
    /// clock, and brings its schema up to date. Missing parent folders are created.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_with(path, StoreOptions::default(), Arc::new(SystemClock))
    }

    /// Like [`Store::open`] with explicit options and clock.
    pub fn open_with(
        path: impl AsRef<Path>,
        options: StoreOptions,
        clock: Arc<dyn Clock>,
    ) -> Result<Self> {
        let path = path.as_ref();
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|source| Error::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let conn = Connection::open(path)?;
        Self::init(conn, options, clock, Some(path.to_path_buf()))
    }

    /// Opens a private in-memory database, for tests and for running without a data folder.
    pub fn open_in_memory() -> Result<Self> {
        Self::open_in_memory_with(StoreOptions::default(), Arc::new(SystemClock))
    }

    /// Like [`Store::open_in_memory`] with explicit options and clock.
    pub fn open_in_memory_with(options: StoreOptions, clock: Arc<dyn Clock>) -> Result<Self> {
        Self::init(Connection::open_in_memory()?, options, clock, None)
    }

    fn init(
        mut conn: Connection,
        options: StoreOptions,
        clock: Arc<dyn Clock>,
        path: Option<PathBuf>,
    ) -> Result<Self> {
        conn.busy_timeout(Duration::from_secs(5))?;
        // In-memory databases report "memory" and ignore WAL; that is fine.
        let _mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
        // `secure_delete` overwrites deleted content with zeros; see "Deleting" in the crate
        // docs.
        conn.execute_batch(
            "PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON; PRAGMA secure_delete = ON;",
        )?;
        schema::migrate(&mut conn)?;
        Ok(Self {
            inner: Arc::new(Inner {
                conn: Mutex::new(conn),
                options,
                clock,
                path,
            }),
        })
    }

    /// The options the store was opened with.
    pub fn options(&self) -> &StoreOptions {
        &self.inner.options
    }

    /// The clock used for timestamps and decay.
    pub fn clock(&self) -> &Arc<dyn Clock> {
        &self.inner.clock
    }

    /// The current time in Unix milliseconds, according to the store's clock.
    pub fn now(&self) -> i64 {
        self.inner.clock.now_ms()
    }

    /// The database file, or `None` for an in-memory store.
    pub fn path(&self) -> Option<&Path> {
        self.inner.path.as_deref()
    }

    /// Locks the connection. A panic while the lock was held cannot leave the database in a
    /// half-written state (every write is a transaction), so a poisoned lock is recovered.
    pub(crate) fn conn(&self) -> MutexGuard<'_, Connection> {
        self.inner
            .conn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_database_uses_wal_and_persists() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("nested").join("spellbar.db");
        {
            let store = Store::open(&path).expect("open");
            assert_eq!(store.path(), Some(path.as_path()));
            store
                .record_selection("te", "apps:terminal")
                .expect("record");
            let mode: String = store
                .conn()
                .query_row("PRAGMA journal_mode", [], |row| row.get(0))
                .expect("pragma");
            assert_eq!(mode, "wal");
        }
        let store = Store::open(&path).expect("reopen");
        assert_eq!(store.frecency_for_query("te").expect("read").len(), 1);
        assert_eq!(
            schema::version(&store.conn()).expect("version"),
            schema::latest_version()
        );
    }

    #[test]
    fn connection_enforces_foreign_keys_and_overwrites_deleted_content() {
        let store = Store::open_in_memory().expect("open");
        let conn = store.conn();
        let foreign_keys: i64 = conn
            .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
            .expect("pragma");
        let secure_delete: i64 = conn
            .query_row("PRAGMA secure_delete", [], |row| row.get(0))
            .expect("pragma");
        assert_eq!((foreign_keys, secure_delete), (1, 1));
    }

    #[test]
    fn clones_share_the_connection() {
        let store = Store::open_in_memory().expect("open");
        let clone = store.clone();
        store.record_selection("x", "a").expect("record");
        assert!(clone.item_usage("a").expect("read").is_some());
        let handle = std::thread::spawn(move || clone.record_selection("x", "b"));
        handle.join().expect("thread").expect("record");
        assert_eq!(store.recent_items(10).expect("read").len(), 2);
    }
}
