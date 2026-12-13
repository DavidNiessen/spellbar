//! Context learning (BAR-15) and dismissed quick key suggestions (BAR-16).
//!
//! A context is a short key naming what the user was doing when they picked an item: the
//! application in front (`app:<id>`), the web site in front (`host:<host>`), the git
//! repository being worked on (`repo:<path>`) or text being selected (`selection`). The
//! engine builds the keys; the store only counts picks per key and item, decayed like
//! frecency.

use std::collections::HashSet;

use rusqlite::{OptionalExtension, params};

use crate::frecency::decay;
use crate::{Result, Store};

/// What the store learned about an item in one context.
#[derive(Debug, Clone, PartialEq)]
pub struct ContextEntry {
    /// The context key.
    pub context: String,
    /// The item.
    pub item_id: String,
    /// The decayed score now. One fresh pick is worth 1.0.
    pub score: f64,
    /// How many times the item was picked in this context (not decayed).
    pub count: u32,
}

impl Store {
    /// Records that the user picked `item_id` in each of `contexts`, in one transaction.
    pub fn record_context(&self, contexts: &[String], item_id: &str) -> Result<()> {
        if contexts.is_empty() {
            return Ok(());
        }
        let now = self.now();
        let half_life = self.options().half_life_ms();
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        for context in contexts {
            let existing: Option<(f64, i64, i64)> = tx
                .prepare_cached(
                    "SELECT score, last_used, count FROM context_usage
                     WHERE context = ?1 AND item_id = ?2",
                )?
                .query_row(params![context, item_id], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })
                .optional()?;
            let (score, last_used, count) = match existing {
                Some((score, last, count)) => (
                    decay(score, last, now, half_life) + 1.0,
                    now.max(last),
                    count.saturating_add(1),
                ),
                None => (1.0, now, 1),
            };
            tx.prepare_cached(
                "INSERT INTO context_usage (context, item_id, score, last_used, count)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (context, item_id) DO UPDATE
                 SET score = excluded.score, last_used = excluded.last_used,
                     count = excluded.count",
            )?
            .execute(params![context, item_id, score, last_used, count])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// What was learned in each of `contexts`, with scores decayed to now, highest first.
    pub fn context_entries(&self, contexts: &[String]) -> Result<Vec<ContextEntry>> {
        let now = self.now();
        let half_life = self.options().half_life_ms();
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(
            "SELECT context, item_id, score, last_used, count FROM context_usage
             WHERE context = ?1",
        )?;
        let mut entries = Vec::new();
        for context in contexts {
            let rows = stmt.query_map([context], |row| {
                Ok(ContextEntry {
                    context: row.get(0)?,
                    item_id: row.get(1)?,
                    score: decay(row.get(2)?, row.get(3)?, now, half_life),
                    count: u32::try_from(row.get::<_, i64>(4)?.max(0)).unwrap_or(u32::MAX),
                })
            })?;
            for row in rows {
                entries.push(row?);
            }
        }
        entries.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.item_id.cmp(&b.item_id))
                .then_with(|| a.context.cmp(&b.context))
        });
        Ok(entries)
    }

    /// Forgets everything learned in contexts.
    pub fn clear_contexts(&self) -> Result<()> {
        self.conn().execute("DELETE FROM context_usage", [])?;
        Ok(())
    }

    /// Remembers that the user does not want a quick key suggested for `item_id`.
    pub fn dismiss_quick_key(&self, item_id: &str) -> Result<()> {
        let now = self.now();
        self.conn().execute(
            "INSERT INTO dismissed_quick_keys (item_id, dismissed_at) VALUES (?1, ?2)
             ON CONFLICT (item_id) DO UPDATE SET dismissed_at = excluded.dismissed_at",
            params![item_id, now],
        )?;
        Ok(())
    }

    /// The items whose quick key suggestion the user dismissed.
    pub fn dismissed_quick_keys(&self) -> Result<HashSet<String>> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached("SELECT item_id FROM dismissed_quick_keys")?;
        let rows = stmt.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<HashSet<String>>>()?)
    }

    /// The items picked at least `min_count` times, most used first, at most `limit`.
    pub fn frequent_items(&self, min_count: u32, limit: usize) -> Result<Vec<crate::ItemUsage>> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(
            "SELECT item_id, count, last_used FROM item_usage WHERE count >= ?1
             ORDER BY count DESC, last_used DESC, item_id LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![min_count, limit], |row| {
            Ok(crate::ItemUsage {
                item_id: row.get(0)?,
                count: u32::try_from(row.get::<_, i64>(1)?.max(0)).unwrap_or(u32::MAX),
                last_used: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use crate::{ManualClock, Store, StoreOptions};

    fn store() -> (Store, Arc<ManualClock>) {
        let clock = Arc::new(ManualClock::new(1_000_000));
        let store =
            Store::open_in_memory_with(StoreOptions::default(), clock.clone()).expect("open");
        (store, clock)
    }

    #[test]
    fn learns_per_context_and_decays() {
        let (store, clock) = store();
        let code = ["app:code".to_owned(), "repo:/src/app".to_owned()];
        store
            .record_context(&code, "apps:terminal")
            .expect("record");
        store
            .record_context(&code, "apps:terminal")
            .expect("record");
        store
            .record_context(&["app:code".to_owned()], "apps:browser")
            .expect("record");

        let entries = store.context_entries(&code).expect("read");
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].item_id, "apps:terminal");
        assert!((entries[0].score - 2.0).abs() < 1e-9);
        assert_eq!(entries[0].count, 2);
        assert!(
            store
                .context_entries(&["app:other".to_owned()])
                .expect("read")
                .is_empty()
        );

        clock.advance(Duration::from_hours(24 * 7));
        let decayed = store.context_entries(&code).expect("read");
        assert!(
            (decayed[0].score - 1.0).abs() < 1e-9,
            "halves per half-life"
        );
    }

    #[test]
    fn resets_forget_contexts() {
        let (store, _) = store();
        let ctx = ["selection".to_owned()];
        store.record_context(&ctx, "a:1").expect("record");
        store.record_context(&ctx, "a:2").expect("record");
        store.reset_item("a:1").expect("reset");
        assert_eq!(store.context_entries(&ctx).expect("read").len(), 1);
        store.reset_all().expect("reset");
        assert!(store.context_entries(&ctx).expect("read").is_empty());
        store.record_context(&ctx, "a:3").expect("record");
        store.clear_contexts().expect("clear");
        assert!(store.context_entries(&ctx).expect("read").is_empty());
    }

    #[test]
    fn remembers_dismissed_quick_keys_until_ranking_is_reset() {
        let (store, _) = store();
        store.dismiss_quick_key("apps:code").expect("dismiss");
        store.dismiss_quick_key("apps:code").expect("dismiss twice");
        assert!(
            store
                .dismissed_quick_keys()
                .expect("read")
                .contains("apps:code")
        );
        store.reset_all().expect("reset");
        assert!(store.dismissed_quick_keys().expect("read").is_empty());
    }

    #[test]
    fn lists_frequent_items() {
        let (store, _) = store();
        for _ in 0..3 {
            store.record_selection("te", "a:often").expect("record");
        }
        store.record_selection("x", "a:once").expect("record");
        let frequent = store.frequent_items(2, 10).expect("read");
        assert_eq!(frequent.len(), 1);
        assert_eq!(frequent[0].item_id, "a:often");
        assert_eq!(frequent[0].count, 3);
    }
}
