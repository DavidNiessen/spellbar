//! Search history (BAR-12): queries the user ran, for ↑ on an empty query.

use rusqlite::params;

use crate::{Result, Store};

/// One remembered query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    /// The query as typed, trimmed.
    pub query: String,
    /// When it was last run, Unix ms.
    pub used_at: i64,
}

impl Store {
    /// Remembers a query. Running the same query again moves it to the newest position.
    /// Blank queries are ignored. Keeps at most [`crate::StoreOptions::history_limit`] entries.
    pub fn push_history(&self, query: &str) -> Result<()> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(());
        }
        let now = self.now();
        let limit = i64::try_from(self.options().history_limit).unwrap_or(i64::MAX);
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        // Delete then insert so the row gets a new, highest id.
        tx.execute("DELETE FROM search_history WHERE query = ?1", [query])?;
        tx.execute(
            "INSERT INTO search_history (query, used_at) VALUES (?1, ?2)",
            params![query, now],
        )?;
        tx.execute(
            "DELETE FROM search_history WHERE id NOT IN
             (SELECT id FROM search_history ORDER BY id DESC LIMIT ?1)",
            [limit],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The most recent queries, newest first.
    pub fn history(&self, limit: usize) -> Result<Vec<HistoryEntry>> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(
            "SELECT query, used_at FROM search_history ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit], |row| {
            Ok(HistoryEntry {
                query: row.get(0)?,
                used_at: row.get(1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Forgets all search history.
    pub fn clear_history(&self) -> Result<()> {
        self.conn().execute("DELETE FROM search_history", [])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::{ManualClock, Store, StoreOptions};

    fn queries(store: &Store) -> Vec<String> {
        store
            .history(100)
            .expect("read")
            .into_iter()
            .map(|e| e.query)
            .collect()
    }

    #[test]
    fn keeps_newest_first_without_duplicates() {
        let clock = Arc::new(ManualClock::new(0));
        let store =
            Store::open_in_memory_with(StoreOptions::default(), clock.clone()).expect("open");
        for q in ["a", "b", " a ", "", "c"] {
            clock.advance(std::time::Duration::from_millis(1));
            store.push_history(q).expect("push");
        }
        assert_eq!(queries(&store), ["c", "a", "b"]);
        assert_eq!(store.history(1).expect("read")[0].used_at, 5);
        store.clear_history().expect("clear");
        assert!(queries(&store).is_empty());
    }

    #[test]
    fn caps_the_number_of_entries() {
        let options = StoreOptions {
            history_limit: 3,
            ..StoreOptions::default()
        };
        let store =
            Store::open_in_memory_with(options, Arc::new(ManualClock::new(0))).expect("open");
        for q in ["1", "2", "3", "4", "5"] {
            store.push_history(q).expect("push");
        }
        assert_eq!(queries(&store), ["5", "4", "3"]);
    }
}
