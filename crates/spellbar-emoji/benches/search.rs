//! Benchmarks `EmojiIndex::search` over the full emoji and symbol set.
//!
//! Besides criterion's statistics, the `latency` group prints p50/p95/p99 per query, measured
//! over many single searches, since the budget is about tail latency per keystroke, and the
//! time to build the index.

use std::hint::black_box;
use std::time::{Duration, Instant};

use criterion::{Criterion, criterion_group, criterion_main};
use spellbar_emoji::EmojiIndex;

/// Typical queries: single letters (many prefix matches), words, multi-word names, keywords,
/// typos (fuzzy), a pasted emoji, a symbol name, and a query that matches nothing.
const QUERIES: &[&str] = &[
    "a",
    "he",
    "heart",
    "smile",
    "thumbs up",
    "flag germany",
    "woman tech",
    "+1",
    "thmbs",
    "hert",
    "👍🏽",
    "arrow",
    "command",
    "xqzv",
];

/// The limit a picker grid would ask for.
const LIMIT: usize = 64;

fn search(c: &mut Criterion) {
    let index = EmojiIndex::global();
    let mut group = c.benchmark_group("search");
    for query in QUERIES {
        group.bench_function(*query, |b| b.iter(|| index.search(black_box(query), LIMIT)));
    }
    group.finish();
    c.bench_function("by_group", |b| {
        b.iter(|| black_box(index.by_group().map(|(_, e)| e.len()).sum::<usize>()));
    });
}

fn build(c: &mut Criterion) {
    let mut group = c.benchmark_group("build");
    group.sample_size(20);
    group.bench_function("EmojiIndex::new", |b| b.iter(EmojiIndex::new));
    group.finish();
}

fn percentile(sorted: &[Duration], p: f64) -> Duration {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    let index = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[index]
}

fn latency(_: &mut Criterion) {
    let start = Instant::now();
    let index = EmojiIndex::new();
    let built = start.elapsed();
    println!(
        "\nlatency over {} emoji and symbols, limit {LIMIT}:",
        index.len()
    );
    println!(
        "{:>14} {:>10} {:>10} {:>10} {:>8}",
        "query", "p50", "p95", "p99", "results"
    );
    for query in QUERIES {
        let mut samples: Vec<Duration> = (0..2_000)
            .map(|_| {
                let start = Instant::now();
                black_box(index.search(black_box(query), LIMIT));
                start.elapsed()
            })
            .collect();
        samples.sort();
        println!(
            "{:>14} {:>10.2?} {:>10.2?} {:>10.2?} {:>8}",
            query,
            percentile(&samples, 0.5),
            percentile(&samples, 0.95),
            percentile(&samples, 0.99),
            index.search(query, LIMIT).len()
        );
    }
    println!("build index: {built:.2?}");
}

criterion_group!(benches, search, build, latency);
criterion_main!(benches);
