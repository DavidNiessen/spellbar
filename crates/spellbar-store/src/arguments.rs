//! The last values of command arguments (BAR-6), so a command opens with what it ran with.

use rusqlite::params;

use crate::{Result, Store};

/// Longest value remembered, in bytes; longer values are not stored.
pub const MAX_ARGUMENT_BYTES: usize = 4096;

impl Store {
    /// Remembers the values an item's arguments ran with, replacing earlier ones. `None`
    /// marks a value that must not be stored (a password); it and empty values are left out,
    /// as are values longer than [`MAX_ARGUMENT_BYTES`].
    pub fn remember_arguments(&self, item_id: &str, values: &[Option<&str>]) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM argument_values WHERE item_id = ?1", [item_id])?;
        {
            let mut insert = tx.prepare_cached(
                "INSERT INTO argument_values (item_id, position, value) VALUES (?1, ?2, ?3)",
            )?;
            for (position, value) in values.iter().enumerate() {
                let Some(value) = value.filter(|v| !v.is_empty() && v.len() <= MAX_ARGUMENT_BYTES)
                else {
                    continue;
                };
                let position = i64::try_from(position).unwrap_or(i64::MAX);
                insert.execute(params![item_id, position, value])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// The remembered values of an item's arguments by position, with `""` for positions
    /// that have none. Empty when nothing is remembered.
    pub fn remembered_arguments(&self, item_id: &str) -> Result<Vec<String>> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(
            "SELECT position, value FROM argument_values WHERE item_id = ?1 ORDER BY position",
        )?;
        let rows = stmt.query_map([item_id], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut values = Vec::new();
        for row in rows {
            let (position, value) = row?;
            let Ok(position) = usize::try_from(position) else {
                continue;
            };
            if position >= values.len() {
                values.resize(position + 1, String::new());
            }
            values[position] = value;
        }
        Ok(values)
    }

    /// Forgets the remembered values of an item's arguments.
    pub fn forget_arguments(&self, item_id: &str) -> Result<()> {
        self.conn()
            .execute("DELETE FROM argument_values WHERE item_id = ?1", [item_id])?;
        Ok(())
    }

    /// Forgets the remembered argument values of every item.
    pub fn forget_all_arguments(&self) -> Result<()> {
        self.conn().execute("DELETE FROM argument_values", [])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_the_last_values_by_position() {
        let store = Store::open_in_memory().expect("open");
        assert!(
            store
                .remembered_arguments("web:translate")
                .expect("read")
                .is_empty()
        );

        store
            .remember_arguments("web:translate", &[Some("hello"), Some("de")])
            .expect("write");
        assert_eq!(
            store.remembered_arguments("web:translate").expect("read"),
            ["hello", "de"]
        );

        // Replaced as a whole; secrets, empty and oversized values are left out.
        let long = "x".repeat(MAX_ARGUMENT_BYTES + 1);
        store
            .remember_arguments("web:translate", &[None, Some(""), Some("fr"), Some(&long)])
            .expect("write");
        assert_eq!(
            store.remembered_arguments("web:translate").expect("read"),
            ["", "", "fr"]
        );

        store.forget_arguments("web:translate").expect("forget");
        assert!(
            store
                .remembered_arguments("web:translate")
                .expect("read")
                .is_empty()
        );
    }
}
