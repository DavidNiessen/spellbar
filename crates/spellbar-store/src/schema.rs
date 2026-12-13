//! Schema and forward-only migrations.
//!
//! The database's `user_version` pragma holds the number of migrations applied. On open,
//! every migration from that index on runs in its own transaction, which also bumps
//! `user_version`, so an interrupted upgrade resumes where it stopped. A file with a higher
//! version than this build knows is refused ([`crate::Error::SchemaTooNew`]) rather than
//! silently misread. Migrations are append-only: never edit one that has shipped.
//!
//! # Version 1
//!
//! ```sql
//! -- Learned ranking: how often and how recently an item was picked for a query prefix.
//! CREATE TABLE frecency (
//!     query_prefix TEXT    NOT NULL,  -- normalised query prefix, '' = any query
//!     item_id      TEXT    NOT NULL,  -- "provider:key"
//!     score        REAL    NOT NULL,  -- decayed score as of last_used
//!     last_used    INTEGER NOT NULL,  -- Unix ms
//!     count        INTEGER NOT NULL,  -- undecayed number of selections, for display
//!     PRIMARY KEY (query_prefix, item_id)
//! ) WITHOUT ROWID;
//! CREATE INDEX frecency_by_item ON frecency (item_id);
//!
//! -- Global usage per item: the "recent" section and "used N times".
//! CREATE TABLE item_usage (
//!     item_id   TEXT    NOT NULL PRIMARY KEY,
//!     count     INTEGER NOT NULL,
//!     last_used INTEGER NOT NULL
//! ) WITHOUT ROWID;
//! CREATE INDEX item_usage_by_last_used ON item_usage (last_used);
//!
//! -- Queries the user ran, newest last; capped on insert.
//! CREATE TABLE search_history (
//!     id      INTEGER PRIMARY KEY,  -- insertion order
//!     query   TEXT    NOT NULL UNIQUE,
//!     used_at INTEGER NOT NULL
//! );
//! ```
//!
//! # Version 2
//!
//! ```sql
//! -- The last values a command's inline arguments ran with (BAR-6), one row per position.
//! -- Password arguments are never stored.
//! CREATE TABLE argument_values (
//!     item_id  TEXT    NOT NULL,
//!     position INTEGER NOT NULL,  -- 0-based argument index
//!     value    TEXT    NOT NULL,
//!     PRIMARY KEY (item_id, position)
//! ) WITHOUT ROWID;
//! ```
//!
//! # Version 3
//!
//! ```sql
//! -- Clipboard history (CLIP-1, CLIP-2): one row per distinct copy. Plaintext metadata only;
//! -- nothing in this table is copied content.
//! CREATE TABLE clipboard_clips (
//!     id              INTEGER PRIMARY KEY,
//!     kind            TEXT    NOT NULL,         -- text, link, color, html, image, files
//!     identity_hash   BLOB    NOT NULL UNIQUE,  -- keyed BLAKE3 of the copy's identity
//!     created_at      INTEGER NOT NULL,         -- Unix ms
//!     last_copied_at  INTEGER NOT NULL,         -- Unix ms
//!     copy_count      INTEGER NOT NULL,
//!     pinned_at       INTEGER,                  -- Unix ms, NULL = not pinned
//!     source_app_id   TEXT,
//!     source_app_name TEXT,
//!     byte_size       INTEGER NOT NULL          -- plaintext bytes of all formats
//! );
//! CREATE INDEX clipboard_clips_by_last_copied ON clipboard_clips (last_copied_at);
//!
//! -- The content of a clip: one encrypted row per format, in the copy's order.
//! CREATE TABLE clipboard_formats (
//!     id         INTEGER PRIMARY KEY,
//!     clip_id    INTEGER NOT NULL REFERENCES clipboard_clips (id) ON DELETE CASCADE,
//!     format     TEXT    NOT NULL,  -- "text/plain", "image/png", ...
//!     nonce      BLOB    NOT NULL,  -- 24 random bytes
//!     ciphertext BLOB    NOT NULL,  -- XChaCha20-Poly1305, tag included
//!     UNIQUE (clip_id, format)
//! );
//!
//! -- A value derived from the clipboard key, to tell a wrong key from damaged data.
//! CREATE TABLE clipboard_key_check (
//!     id    INTEGER PRIMARY KEY CHECK (id = 1),
//!     value BLOB    NOT NULL
//! );
//! ```
//!
//! # Version 4
//!
//! ```sql
//! -- Context learning (BAR-15): how often and how recently an item was picked in a context,
//! -- such as an application in front ("app:org.mozilla.firefox"), a web site
//! -- ("host:github.com"), a git repository ("repo:/home/me/code/app") or with text selected
//! -- ("selection"). Decays like frecency.
//! CREATE TABLE context_usage (
//!     context   TEXT    NOT NULL,
//!     item_id   TEXT    NOT NULL,
//!     score     REAL    NOT NULL,  -- decayed score as of last_used
//!     last_used INTEGER NOT NULL,  -- Unix ms
//!     count     INTEGER NOT NULL,
//!     PRIMARY KEY (context, item_id)
//! ) WITHOUT ROWID;
//! CREATE INDEX context_usage_by_item ON context_usage (item_id);
//!
//! -- Quick key suggestions the user dismissed (BAR-16): not suggested again for the item.
//! CREATE TABLE dismissed_quick_keys (
//!     item_id      TEXT    NOT NULL PRIMARY KEY,
//!     dismissed_at INTEGER NOT NULL  -- Unix ms
//! ) WITHOUT ROWID;
//! ```
//!
//! Design notes:
//!
//! - `frecency` is keyed by prefix first, so the one lookup per keystroke
//!   (`WHERE query_prefix = ?`) is a range scan of the primary key. `WITHOUT ROWID` stores
//!   rows in that key's order and avoids a second B-tree. The secondary index serves
//!   per-item reads and resets.
//! - Storing the decayed score with its timestamp makes reads O(1) per row and writes a
//!   single upsert; no event log is needed.
//! - `search_history.query` is unique: running a query again moves it to the end instead of
//!   adding a duplicate, which is what ↑ navigation wants.
//! - Clipboard content lives in `clipboard_formats`, apart from the metadata, so listing the
//!   history never reads blobs. The unique index on `(clip_id, format)` also carries the
//!   rowid, so the format names of a clip are read from the index alone. Format rows are
//!   deleted with their clip by the foreign key.
//! - `clipboard_clips.identity_hash` is keyed with a secret derived from the clipboard key: a
//!   plain hash would let anyone with the file confirm a guess of what was copied.
//! - There is no full-text index over clipboard content: it would store the content in
//!   plaintext. The app searches decrypted text in memory instead.

use rusqlite::{Connection, Transaction};

use crate::{Error, Result};

/// The migrations, in order. Index `n` upgrades `user_version` `n` to `n + 1`.
const MIGRATIONS: &[&str] = &[
    // 1: frecency, item usage, search history.
    "
    CREATE TABLE frecency (
        query_prefix TEXT    NOT NULL,
        item_id      TEXT    NOT NULL,
        score        REAL    NOT NULL,
        last_used    INTEGER NOT NULL,
        count        INTEGER NOT NULL,
        PRIMARY KEY (query_prefix, item_id)
    ) WITHOUT ROWID;
    CREATE INDEX frecency_by_item ON frecency (item_id);

    CREATE TABLE item_usage (
        item_id   TEXT    NOT NULL PRIMARY KEY,
        count     INTEGER NOT NULL,
        last_used INTEGER NOT NULL
    ) WITHOUT ROWID;
    CREATE INDEX item_usage_by_last_used ON item_usage (last_used);

    CREATE TABLE search_history (
        id      INTEGER PRIMARY KEY,
        query   TEXT    NOT NULL UNIQUE,
        used_at INTEGER NOT NULL
    );
    ",
    // 2: remembered argument values.
    "
    CREATE TABLE argument_values (
        item_id  TEXT    NOT NULL,
        position INTEGER NOT NULL,
        value    TEXT    NOT NULL,
        PRIMARY KEY (item_id, position)
    ) WITHOUT ROWID;
    ",
    // 3: clipboard history.
    "
    CREATE TABLE clipboard_clips (
        id              INTEGER PRIMARY KEY,
        kind            TEXT    NOT NULL,
        identity_hash   BLOB    NOT NULL UNIQUE,
        created_at      INTEGER NOT NULL,
        last_copied_at  INTEGER NOT NULL,
        copy_count      INTEGER NOT NULL,
        pinned_at       INTEGER,
        source_app_id   TEXT,
        source_app_name TEXT,
        byte_size       INTEGER NOT NULL
    );
    CREATE INDEX clipboard_clips_by_last_copied ON clipboard_clips (last_copied_at);

    CREATE TABLE clipboard_formats (
        id         INTEGER PRIMARY KEY,
        clip_id    INTEGER NOT NULL REFERENCES clipboard_clips (id) ON DELETE CASCADE,
        format     TEXT    NOT NULL,
        nonce      BLOB    NOT NULL,
        ciphertext BLOB    NOT NULL,
        UNIQUE (clip_id, format)
    );

    CREATE TABLE clipboard_key_check (
        id    INTEGER PRIMARY KEY CHECK (id = 1),
        value BLOB    NOT NULL
    );
    ",
    // 4: context learning and dismissed quick key suggestions.
    "
    CREATE TABLE context_usage (
        context   TEXT    NOT NULL,
        item_id   TEXT    NOT NULL,
        score     REAL    NOT NULL,
        last_used INTEGER NOT NULL,
        count     INTEGER NOT NULL,
        PRIMARY KEY (context, item_id)
    ) WITHOUT ROWID;
    CREATE INDEX context_usage_by_item ON context_usage (item_id);

    CREATE TABLE dismissed_quick_keys (
        item_id      TEXT    NOT NULL PRIMARY KEY,
        dismissed_at INTEGER NOT NULL
    ) WITHOUT ROWID;
    ",
];

/// The schema version this build migrates to.
pub fn latest_version() -> u32 {
    u32::try_from(MIGRATIONS.len()).unwrap_or(u32::MAX)
}

/// Reads the schema version of a database.
pub fn version(conn: &Connection) -> Result<u32> {
    Ok(conn.query_row("PRAGMA user_version", [], |row| row.get(0))?)
}

/// Applies all pending migrations. Returns the number applied.
pub fn migrate(conn: &mut Connection) -> Result<usize> {
    migrate_with(conn, MIGRATIONS)
}

fn migrate_with(conn: &mut Connection, migrations: &[&str]) -> Result<usize> {
    let found = version(conn)?;
    let supported = u32::try_from(migrations.len()).unwrap_or(u32::MAX);
    if found > supported {
        return Err(Error::SchemaTooNew { found, supported });
    }
    let pending = &migrations[found as usize..];
    for (offset, sql) in pending.iter().enumerate() {
        let target = found as usize + offset + 1;
        let tx = conn.transaction()?;
        apply(&tx, sql, target)?;
        tx.commit()?;
        log::info!("store schema migrated to version {target}");
    }
    Ok(pending.len())
}

fn apply(tx: &Transaction<'_>, sql: &str, target: usize) -> Result<()> {
    tx.execute_batch(sql)?;
    // PRAGMA arguments cannot be bound parameters; `target` is an integer we produced.
    tx.execute_batch(&format!("PRAGMA user_version = {target}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_a_fresh_database_once() {
        let mut conn = Connection::open_in_memory().expect("open");
        assert_eq!(migrate(&mut conn).expect("migrate"), MIGRATIONS.len());
        assert_eq!(version(&conn).expect("version"), latest_version());
        assert_eq!(migrate(&mut conn).expect("migrate again"), 0);
    }

    #[test]
    fn applies_only_new_migrations() {
        let mut conn = Connection::open_in_memory().expect("open");
        let first = ["CREATE TABLE a (x INTEGER);"];
        assert_eq!(migrate_with(&mut conn, &first).expect("v1"), 1);
        let both = ["CREATE TABLE a (x INTEGER);", "CREATE TABLE b (y INTEGER);"];
        assert_eq!(migrate_with(&mut conn, &both).expect("v2"), 1);
        assert_eq!(version(&conn).expect("version"), 2);
    }

    #[test]
    fn failed_migration_rolls_back_and_keeps_the_version() {
        let mut conn = Connection::open_in_memory().expect("open");
        let migrations = ["CREATE TABLE a (x INTEGER);", "CREATE TABLE b (; nonsense"];
        assert!(migrate_with(&mut conn, &migrations).is_err());
        assert_eq!(version(&conn).expect("version"), 1);
    }

    #[test]
    fn refuses_newer_schemas() {
        let mut conn = Connection::open_in_memory().expect("open");
        conn.execute_batch("PRAGMA user_version = 99").expect("set");
        let err = migrate(&mut conn).expect_err("too new");
        assert!(
            matches!(err, Error::SchemaTooNew { found: 99, .. }),
            "{err}"
        );
    }
}
