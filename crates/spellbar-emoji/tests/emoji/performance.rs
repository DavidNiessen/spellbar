//! A loose guard against slow searches, in optimised builds only (`cargo test --release`);
//! `cargo bench -p spellbar-emoji` measures properly.

#![cfg(not(debug_assertions))]

use std::time::{Duration, Instant};

use crate::index;

#[test]
fn typical_queries_stay_well_under_a_millisecond() {
    let index = index();
    for query in [
        "a",
        "he",
        "heart",
        "smile",
        "thumbs up",
        "hert",
        "👍🏽",
        "arrow",
        "xqzv",
    ] {
        let mut samples: Vec<Duration> = (0..200)
            .map(|_| {
                let start = Instant::now();
                std::hint::black_box(index.search(std::hint::black_box(query), 64));
                start.elapsed()
            })
            .collect();
        samples.sort();
        let p95 = samples[samples.len() * 95 / 100];
        // About 0.1 ms on a shared container; the margin absorbs slow CI machines.
        assert!(p95 < Duration::from_millis(1), "{query}: p95 {p95:?}");
    }
}
