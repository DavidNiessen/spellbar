//! Moving what the store learned about one provider's items to another provider ID, for
//! when a provider is renamed (built-in commands are named after the product).

use crate::{Result, Store};

/// Tables keyed by an item ID (`provider:key`).
const ITEM_TABLES: &[&str] = &["frecency", "item_usage", "argument_values"];

impl Store {
    /// Moves every row of the items of provider `from` to provider `to`: frecency, usage and
    /// remembered argument values. A row `to` already has wins over the one of `from`, which
    /// is dropped. Returns how many rows moved.
    pub fn rename_provider(&self, from: &str, to: &str) -> Result<usize> {
        if from == to {
            return Ok(0);
        }
        let old_prefix = format!("{from}:");
        let new_prefix = format!("{to}:");
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let mut moved = 0;
        for table in ITEM_TABLES {
            // `substr` and a length compare rather than LIKE, whose `_` and `%` an ID may hold.
            moved += tx.execute(
                &format!(
                    "UPDATE OR IGNORE {table} SET item_id = ?2 || substr(item_id, length(?1) + 1) \
                     WHERE substr(item_id, 1, length(?1)) = ?1"
                ),
                (&old_prefix, &new_prefix),
            )?;
            tx.execute(
                &format!("DELETE FROM {table} WHERE substr(item_id, 1, length(?1)) = ?1"),
                [&old_prefix],
            )?;
        }
        tx.commit()?;
        Ok(moved)
    }
}

#[cfg(test)]
mod tests {
    use crate::Store;

    fn learned(store: &Store, query: &str) -> Vec<String> {
        let mut ids: Vec<String> = store
            .frecency_for_query(query)
            .expect("read")
            .into_iter()
            .map(|entry| entry.item_id)
            .collect();
        ids.sort();
        ids
    }

    #[test]
    fn moves_frecency_usage_and_arguments_to_the_new_provider() {
        let store = Store::open_in_memory().expect("store");
        store.record_selection("em", "old:emoji").expect("select");
        store.record_selection("em", "apps:emacs").expect("select");
        store
            .record_selection("em", "older:emblem")
            .expect("select");
        store
            .remember_arguments("old:search", &[Some("rust")])
            .expect("arguments");

        // Prefixes "", "e" and "em", the usage row and the argument.
        assert_eq!(store.rename_provider("old", "new").expect("renamed"), 5);

        // Only exact provider matches move.
        assert_eq!(
            learned(&store, "em"),
            ["apps:emacs", "new:emoji", "older:emblem"]
        );
        assert_eq!(store.item_usage("old:emoji").expect("usage"), None);
        assert!(store.item_usage("new:emoji").expect("usage").is_some());
        assert_eq!(
            store.remembered_arguments("new:search").expect("arguments"),
            ["rust"]
        );
        assert!(
            store
                .remembered_arguments("old:search")
                .expect("arguments")
                .is_empty()
        );
    }

    #[test]
    fn keeps_the_new_providers_rows() {
        let store = Store::open_in_memory().expect("store");
        store.record_selection("", "old:emoji").expect("select");
        store.record_selection("", "new:emoji").expect("select");
        store.record_selection("", "new:emoji").expect("select");
        store.rename_provider("old", "new").expect("renamed");
        let usage = store.item_usage("new:emoji").expect("usage").expect("kept");
        assert_eq!(usage.count, 2);
        assert_eq!(learned(&store, ""), ["new:emoji"]);
        assert_eq!(store.rename_provider("same", "same").expect("nothing"), 0);
    }
}
