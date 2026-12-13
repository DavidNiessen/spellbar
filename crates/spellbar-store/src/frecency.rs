//! Frecency per query prefix and global item usage.

use rusqlite::{OptionalExtension, Transaction, params};

use crate::{Result, Store};

/// Longest query prefix recorded, in characters. Longer queries share the entry of their
/// first `MAX_PREFIX_CHARS` characters.
pub const MAX_PREFIX_CHARS: usize = 12;

/// What the store learned about an item for one query prefix.
#[derive(Debug, Clone, PartialEq)]
pub struct FrecencyEntry {
    /// The normalised query prefix (`""` for any query).
    pub query_prefix: String,
    /// The item.
    pub item_id: String,
    /// The decayed score now. One fresh selection is worth 1.0.
    pub score: f64,
    /// When the item was last picked for this prefix, Unix ms.
    pub last_used: i64,
    /// How many times the item was picked for this prefix (not decayed).
    pub count: u32,
}

/// Global usage of an item, independent of the query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemUsage {
    /// The item.
    pub item_id: String,
    /// Number of selections.
    pub count: u32,
    /// Last selection, Unix ms.
    pub last_used: i64,
}

/// Normalises a query for frecency: trimmed, lowercased, runs of whitespace collapsed to one
/// space, and cut to [`MAX_PREFIX_CHARS`] characters.
pub fn normalize_query(query: &str) -> String {
    let mut out = String::with_capacity(query.len().min(4 * MAX_PREFIX_CHARS));
    let mut chars = 0;
    for (i, word) in query.split_whitespace().enumerate() {
        if i > 0 {
            if chars == MAX_PREFIX_CHARS {
                break;
            }
            out.push(' ');
            chars += 1;
        }
        for c in word.chars().flat_map(char::to_lowercase) {
            if chars == MAX_PREFIX_CHARS {
                break;
            }
            out.push(c);
            chars += 1;
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// Every prefix of the normalised query that a selection is recorded for: the empty prefix,
/// then each character prefix, skipping those that end in a space (a trimmed query never
/// does).
pub fn query_prefixes(query: &str) -> Vec<String> {
    let normalized = normalize_query(query);
    let mut prefixes = Vec::with_capacity(MAX_PREFIX_CHARS + 1);
    prefixes.push(String::new());
    for (i, c) in normalized.char_indices() {
        if c != ' ' {
            prefixes.push(normalized[..i + c.len_utf8()].to_owned());
        }
    }
    prefixes
}

/// Decays `score`, last updated at `last_used`, to `now`. Time running backwards (a clock
/// change) does not increase a score.
pub fn decay(score: f64, last_used: i64, now: i64, half_life_ms: f64) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    let elapsed = now.saturating_sub(last_used).max(0) as f64;
    score * (-elapsed / half_life_ms).exp2()
}

fn to_count(value: i64) -> u32 {
    u32::try_from(value.max(0)).unwrap_or(u32::MAX)
}

impl Store {
    /// Records that the user picked `item_id` after typing `query`: frecency for every prefix
    /// of the query (see [`query_prefixes`]) and the item's global usage, in one transaction.
    pub fn record_selection(&self, query: &str, item_id: &str) -> Result<()> {
        let now = self.now();
        let half_life = self.options().half_life_ms();
        let prefixes = query_prefixes(query);
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        for prefix in &prefixes {
            bump(&tx, prefix, item_id, now, half_life)?;
        }
        tx.execute(
            "INSERT INTO item_usage (item_id, count, last_used) VALUES (?1, 1, ?2)
             ON CONFLICT (item_id) DO UPDATE
             SET count = count + 1, last_used = max(last_used, excluded.last_used)",
            params![item_id, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// What was learned for `query` (normalised with [`normalize_query`]), with scores
    /// decayed to now, highest first.
    pub fn frecency_for_query(&self, query: &str) -> Result<Vec<FrecencyEntry>> {
        let prefix = normalize_query(query);
        self.select_frecency(
            "SELECT query_prefix, item_id, score, last_used, count
             FROM frecency WHERE query_prefix = ?1",
            &prefix,
        )
    }

    /// Every prefix learned for one item, with scores decayed to now, highest first. This is
    /// what the "why is this first?" view lists as learned shortcuts.
    pub fn frecency_for_item(&self, item_id: &str) -> Result<Vec<FrecencyEntry>> {
        self.select_frecency(
            "SELECT query_prefix, item_id, score, last_used, count
             FROM frecency WHERE item_id = ?1",
            item_id,
        )
    }

    fn select_frecency(&self, sql: &str, key: &str) -> Result<Vec<FrecencyEntry>> {
        let now = self.now();
        let half_life = self.options().half_life_ms();
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(sql)?;
        let rows = stmt.query_map([key], |row| {
            let score: f64 = row.get(2)?;
            let last_used: i64 = row.get(3)?;
            Ok(FrecencyEntry {
                query_prefix: row.get(0)?,
                item_id: row.get(1)?,
                score: decay(score, last_used, now, half_life),
                last_used,
                count: to_count(row.get(4)?),
            })
        })?;
        let mut entries = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        entries.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.query_prefix.cmp(&b.query_prefix))
                .then_with(|| a.item_id.cmp(&b.item_id))
        });
        Ok(entries)
    }

    /// Forgets one learned prefix of an item, and every longer prefix that starts with it
    /// (forgetting `"te"` also forgets `"ter"` and `"term"`). Returns the rows removed.
    pub fn forget_prefix(&self, query_prefix: &str, item_id: &str) -> Result<usize> {
        let prefix = normalize_query(query_prefix);
        let conn = self.conn();
        // `substr` instead of LIKE: prefixes may contain `%` and `_`.
        let removed = conn.execute(
            "DELETE FROM frecency
             WHERE item_id = ?1 AND substr(query_prefix, 1, length(?2)) = ?2",
            params![item_id, prefix],
        )?;
        Ok(removed)
    }

    /// Forgets everything learned about an item (BAR-3 "reset ranking"): its frecency for all
    /// prefixes, its global usage and what was learned about it in contexts.
    pub fn reset_item(&self, item_id: &str) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM frecency WHERE item_id = ?1", [item_id])?;
        tx.execute("DELETE FROM item_usage WHERE item_id = ?1", [item_id])?;
        tx.execute("DELETE FROM context_usage WHERE item_id = ?1", [item_id])?;
        tx.commit()?;
        Ok(())
    }

    /// Forgets all frecency, usage and context data, and the dismissed quick key
    /// suggestions: ranking starts over as on a new install.
    pub fn reset_all(&self) -> Result<()> {
        self.conn().execute_batch(
            "DELETE FROM frecency; DELETE FROM item_usage; DELETE FROM context_usage;
             DELETE FROM dismissed_quick_keys;",
        )?;
        Ok(())
    }

    /// Global usage of one item, if it was ever picked.
    pub fn item_usage(&self, item_id: &str) -> Result<Option<ItemUsage>> {
        let conn = self.conn();
        let usage = conn
            .prepare_cached("SELECT item_id, count, last_used FROM item_usage WHERE item_id = ?1")?
            .query_row([item_id], read_usage)
            .optional()?;
        Ok(usage)
    }

    /// The most recently used items, newest first.
    pub fn recent_items(&self, limit: usize) -> Result<Vec<ItemUsage>> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(
            "SELECT item_id, count, last_used FROM item_usage
             ORDER BY last_used DESC, item_id LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit], read_usage)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// The most recently used items whose IDs start with `prefix`, newest first: one
    /// provider's share of the recent list, such as the files opened through Spellbar
    /// (`"recent:"`).
    pub fn recent_items_with_prefix(&self, prefix: &str, limit: usize) -> Result<Vec<ItemUsage>> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let conn = self.conn();
        // `substr` instead of LIKE: IDs may contain `%` and `_`.
        let mut stmt = conn.prepare_cached(
            "SELECT item_id, count, last_used FROM item_usage
             WHERE substr(item_id, 1, length(?1)) = ?1
             ORDER BY last_used DESC, item_id LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![prefix, limit], read_usage)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Deletes frecency rows whose decayed score fell below `min_score` (for example 0.01,
    /// about 46 days of disuse with a 7-day half-life). Keeps the table small; run it at
    /// startup or once a day. Returns the rows removed.
    pub fn prune(&self, min_score: f64) -> Result<usize> {
        let now = self.now();
        let half_life = self.options().half_life_ms();
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let stale: Vec<(String, String)> = {
            let mut stmt =
                tx.prepare("SELECT query_prefix, item_id, score, last_used FROM frecency")?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, f64>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })?;
            let mut stale = Vec::new();
            for row in rows {
                let (prefix, item, score, last_used) = row?;
                if decay(score, last_used, now, half_life) < min_score {
                    stale.push((prefix, item));
                }
            }
            stale
        };
        {
            let mut delete =
                tx.prepare("DELETE FROM frecency WHERE query_prefix = ?1 AND item_id = ?2")?;
            for (prefix, item) in &stale {
                delete.execute(params![prefix, item])?;
            }
        }
        tx.commit()?;
        Ok(stale.len())
    }
}

fn read_usage(row: &rusqlite::Row<'_>) -> rusqlite::Result<ItemUsage> {
    Ok(ItemUsage {
        item_id: row.get(0)?,
        count: to_count(row.get(1)?),
        last_used: row.get(2)?,
    })
}

/// Adds one selection to a (prefix, item) row, decaying the old score to `now` first.
fn bump(
    tx: &Transaction<'_>,
    prefix: &str,
    item_id: &str,
    now: i64,
    half_life_ms: f64,
) -> Result<()> {
    let existing: Option<(f64, i64, i64)> = tx
        .prepare_cached(
            "SELECT score, last_used, count FROM frecency
             WHERE query_prefix = ?1 AND item_id = ?2",
        )?
        .query_row(params![prefix, item_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .optional()?;
    let (score, last_used, count) = match existing {
        // A clock that went backwards keeps the later timestamp so decay stays monotonic.
        Some((score, last, count)) => (
            decay(score, last, now, half_life_ms) + 1.0,
            now.max(last),
            count.saturating_add(1),
        ),
        None => (1.0, now, 1),
    };
    tx.prepare_cached(
        "INSERT INTO frecency (query_prefix, item_id, score, last_used, count)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (query_prefix, item_id) DO UPDATE
         SET score = excluded.score, last_used = excluded.last_used, count = excluded.count",
    )?
    .execute(params![prefix, item_id, score, last_used, count])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;
    use crate::{Clock, ManualClock, StoreOptions};

    const DAY: Duration = Duration::from_hours(24);

    fn store() -> (Store, Arc<ManualClock>) {
        let clock = Arc::new(ManualClock::new(1_000_000));
        let store =
            Store::open_in_memory_with(StoreOptions::default(), clock.clone()).expect("open");
        (store, clock)
    }

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn normalizes_queries() {
        let cases = [
            ("", ""),
            ("   ", ""),
            ("Term", "term"),
            ("  Visual   Code  ", "visual code"),
            ("Visual Studio", "visual studi"),
            ("ÉCOLE", "école"),
            ("abcdefghijklmnop", "abcdefghijkl"),
            ("abcdefghijk lmn", "abcdefghijk"),
            ("日本語の入力ソフトウェアを開く", "日本語の入力ソフトウェア"),
        ];
        for (input, expected) in cases {
            assert_eq!(normalize_query(input), expected, "{input:?}");
        }
    }

    #[test]
    fn prefixes_include_empty_and_skip_spaces() {
        assert_eq!(query_prefixes("Te"), ["", "t", "te"]);
        assert_eq!(query_prefixes("a b"), ["", "a", "a b"]);
        assert_eq!(query_prefixes(""), [""]);
        assert_eq!(query_prefixes("abcdefghijklmnop").len(), 13);
    }

    #[test]
    fn decay_halves_per_half_life() {
        let half_life = 1000.0;
        assert!(approx(decay(8.0, 0, 0, half_life), 8.0));
        assert!(approx(decay(8.0, 0, 1000, half_life), 4.0));
        assert!(approx(decay(8.0, 0, 3000, half_life), 1.0));
        // Clock moved backwards: no growth.
        assert!(approx(decay(8.0, 1000, 0, half_life), 8.0));
    }

    #[test]
    fn records_every_prefix() {
        let (store, _) = store();
        store
            .record_selection("Term", "apps:terminal")
            .expect("record");
        for prefix in ["", "t", "te", "ter", "term"] {
            let entries = store.frecency_for_query(prefix).expect("read");
            assert_eq!(entries.len(), 1, "{prefix}");
            assert!(approx(entries[0].score, 1.0));
            assert_eq!(entries[0].count, 1);
        }
        assert!(store.frecency_for_query("termi").expect("read").is_empty());
        // Lookups are normalised too.
        assert_eq!(store.frecency_for_query("  TE ").expect("read").len(), 1);
    }

    #[test]
    fn scores_decay_and_accumulate() {
        let (store, clock) = store();
        store.record_selection("te", "a").expect("record");
        clock.advance(7 * DAY);
        let entry = &store.frecency_for_query("te").expect("read")[0];
        assert!(approx(entry.score, 0.5), "{}", entry.score);

        store.record_selection("te", "a").expect("record");
        let entry = &store.frecency_for_query("te").expect("read")[0];
        assert!(approx(entry.score, 1.5), "{}", entry.score);
        assert_eq!(entry.count, 2);
        assert_eq!(entry.last_used, clock.now_ms());
    }

    #[test]
    fn half_life_is_configurable() {
        let clock = Arc::new(ManualClock::new(0));
        let options = StoreOptions {
            half_life: DAY,
            ..StoreOptions::default()
        };
        let store = Store::open_in_memory_with(options, clock.clone()).expect("open");
        store.record_selection("x", "a").expect("record");
        clock.advance(2 * DAY);
        let entry = &store.frecency_for_query("x").expect("read")[0];
        assert!(approx(entry.score, 0.25), "{}", entry.score);
    }

    #[test]
    fn orders_by_current_score() {
        let (store, clock) = store();
        store.record_selection("te", "old").expect("record");
        store.record_selection("te", "old").expect("record");
        clock.advance(14 * DAY); // old: 2 -> 0.5
        store.record_selection("te", "new").expect("record");
        let entries = store.frecency_for_query("te").expect("read");
        let ids: Vec<_> = entries.iter().map(|e| e.item_id.as_str()).collect();
        assert_eq!(ids, ["new", "old"]);
    }

    #[test]
    fn tracks_global_usage_and_recents() {
        let (store, clock) = store();
        store.record_selection("a", "one").expect("record");
        clock.advance(Duration::from_secs(1));
        store.record_selection("b", "two").expect("record");
        clock.advance(Duration::from_secs(1));
        store.record_selection("", "one").expect("record");

        let usage = store.item_usage("one").expect("read").expect("present");
        assert_eq!(usage.count, 2);
        assert_eq!(usage.last_used, clock.now_ms());
        let recent: Vec<_> = store
            .recent_items(10)
            .expect("read")
            .into_iter()
            .map(|u| u.item_id)
            .collect();
        assert_eq!(recent, ["one", "two"]);
        assert_eq!(store.recent_items(1).expect("read").len(), 1);
        assert!(store.item_usage("three").expect("read").is_none());
    }

    #[test]
    fn recent_items_of_one_provider() {
        let (store, clock) = store();
        for id in ["recent:/a_b", "apps:x", "recent:/c%d", "recently:/z"] {
            store.record_selection("", id).expect("record");
            clock.advance(Duration::from_secs(1));
        }
        let ids: Vec<_> = store
            .recent_items_with_prefix("recent:", 10)
            .expect("read")
            .into_iter()
            .map(|u| u.item_id)
            .collect();
        assert_eq!(ids, ["recent:/c%d", "recent:/a_b"]);
        assert_eq!(
            store
                .recent_items_with_prefix("recent:", 1)
                .expect("read")
                .len(),
            1
        );
    }

    #[test]
    fn reset_item_forgets_everything_about_it() {
        let (store, _) = store();
        store.record_selection("term", "a").expect("record");
        store.record_selection("term", "b").expect("record");
        store.reset_item("a").expect("reset");
        assert!(store.frecency_for_item("a").expect("read").is_empty());
        assert!(store.item_usage("a").expect("read").is_none());
        assert_eq!(store.frecency_for_item("b").expect("read").len(), 5);
        store.reset_all().expect("reset all");
        assert!(store.recent_items(10).expect("read").is_empty());
    }

    #[test]
    fn forget_prefix_removes_longer_prefixes_too() {
        let (store, _) = store();
        store.record_selection("te_x", "a").expect("record");
        assert_eq!(store.forget_prefix("TE", "a").expect("forget"), 3);
        let left: Vec<_> = store
            .frecency_for_item("a")
            .expect("read")
            .into_iter()
            .map(|e| e.query_prefix)
            .collect();
        assert_eq!(left.len(), 2);
        assert!(left.contains(&String::new()) && left.contains(&"t".to_owned()));
    }

    #[test]
    fn prune_drops_faded_entries() {
        let (store, clock) = store();
        store.record_selection("a", "old").expect("record");
        clock.advance(70 * DAY);
        store.record_selection("b", "new").expect("record");
        // "old" has 2 rows ("", "a"), both at 2^-10.
        assert_eq!(store.prune(0.01).expect("prune"), 2);
        assert!(store.frecency_for_item("old").expect("read").is_empty());
        assert_eq!(store.frecency_for_item("new").expect("read").len(), 2);
    }
}
