//! How much the database holds of each kind, for the privacy dashboard: rows, and the bytes
//! their content takes (as stored, so clipboard content counts encrypted).

use crate::{Result, Store};

/// Rows and bytes of one kind of data.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    /// How many entries.
    pub rows: u64,
    /// The bytes their content takes.
    pub bytes: u64,
}

/// What the database holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DataUsage {
    /// Clips and their content.
    pub clipboard: Usage,
    /// What ranking learned: picks per query prefix, per item and per context.
    pub frecency: Usage,
    /// Searches typed in root search.
    pub search_history: Usage,
    /// Remembered argument values of commands.
    pub arguments: Usage,
    /// The database file, its write-ahead log included, in bytes; 0 in memory.
    pub file_bytes: u64,
}

impl Store {
    /// Counts what the database holds of each kind.
    pub fn data_usage(&self) -> Result<DataUsage> {
        let conn = self.conn();
        let usage = |sql: &str| -> Result<Usage> {
            let (rows, bytes): (i64, i64) =
                conn.query_row(sql, [], |row| Ok((row.get(0)?, row.get(1)?)))?;
            Ok(Usage {
                rows: u64::try_from(rows).unwrap_or(0),
                bytes: u64::try_from(bytes).unwrap_or(0),
            })
        };
        let clips = usage(
            "SELECT COUNT(*), COALESCE(SUM(COALESCE(length(source_app_id), 0) + COALESCE(length(source_app_name), 0)), 0) \
             FROM clipboard_clips",
        )?;
        let content = usage(
            "SELECT COUNT(*), COALESCE(SUM(length(ciphertext) + length(nonce) + length(format)), 0) \
             FROM clipboard_formats",
        )?;
        let prefixes = usage(
            "SELECT COUNT(*), COALESCE(SUM(length(query_prefix) + length(item_id) + 16), 0) \
             FROM frecency",
        )?;
        let items =
            usage("SELECT COUNT(*), COALESCE(SUM(length(item_id) + 16), 0) FROM item_usage")?;
        let contexts = usage(
            "SELECT COUNT(*), COALESCE(SUM(length(context) + length(item_id) + 16), 0) \
             FROM context_usage",
        )?;
        let search_history =
            usage("SELECT COUNT(*), COALESCE(SUM(length(query) + 8), 0) FROM search_history")?;
        let arguments = usage(
            "SELECT COUNT(*), COALESCE(SUM(length(item_id) + length(value) + 8), 0) \
             FROM argument_values",
        )?;
        drop(conn);
        let file_bytes = self.path().map_or(0, |path| {
            let mut wal = path.as_os_str().to_owned();
            wal.push("-wal");
            [path.to_path_buf(), wal.into()]
                .iter()
                .filter_map(|file| std::fs::metadata(file).ok())
                .map(|meta| meta.len())
                .sum()
        });
        Ok(DataUsage {
            clipboard: Usage {
                rows: clips.rows,
                bytes: clips.bytes + content.bytes,
            },
            frecency: Usage {
                rows: prefixes.rows + contexts.rows,
                bytes: prefixes.bytes + items.bytes + contexts.bytes,
            },
            search_history,
            arguments,
            file_bytes,
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::Store;

    #[test]
    fn counts_each_kind() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(dir.path().join("spellbar.db")).expect("open");
        let empty = store.data_usage().expect("usage");
        assert_eq!(empty.frecency.rows, 0);
        assert_eq!(empty.clipboard.rows, 0);
        store
            .record_selection("te", "apps:terminal")
            .expect("record");
        store.push_history("terminal").expect("history");
        store
            .remember_arguments("quicklinks:search", &[Some("rust")])
            .expect("remember");
        let usage = store.data_usage().expect("usage");
        assert!(usage.frecency.rows >= 1 && usage.frecency.bytes > 0);
        assert_eq!(usage.search_history.rows, 1);
        assert_eq!(usage.arguments.rows, 1);
        assert!(usage.file_bytes > 0);
        store.reset_all().expect("reset");
        store.clear_history().expect("clear");
        store.forget_all_arguments().expect("forget");
        let cleared = store.data_usage().expect("usage");
        assert_eq!(cleared.frecency.rows, 0);
        assert_eq!(cleared.search_history.rows, 0);
        assert_eq!(cleared.arguments.rows, 0);
    }
}
