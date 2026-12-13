//! Measurements of the search engine in this process: keystroke latency over a large corpus,
//! the time to build and first search it, and the memory it takes.

use std::hint::black_box;
use std::time::{Duration, Instant};

use crate::corpus;
use crate::report::Metric;
use crate::stats::{millis, percentile};

/// Results per section, as the bar asks for.
const LIMIT: usize = 8;

/// Keystroke latency: every prefix of every [`corpus::TYPED`] query, as typing produces them,
/// `rounds` times. Reports p50 and p95 under `name`.
fn keystrokes(name: &str, size: usize, rounds: usize) -> Vec<Metric> {
    let engine = corpus::engine(size);
    engine.search("warm up", LIMIT);
    let mut samples = Vec::new();
    for _ in 0..rounds {
        for query in corpus::TYPED {
            let mut typed = String::new();
            for character in query.chars() {
                typed.push(character);
                let start = Instant::now();
                black_box(engine.search(black_box(&typed), LIMIT));
                samples.push(start.elapsed());
            }
        }
    }
    let p50 = percentile(&samples, 0.5).unwrap_or_default();
    let p95 = percentile(&samples, 0.95).unwrap_or_default();
    vec![
        Metric::ms(&format!("{name}-p50-ms"), millis(p50)),
        Metric::ms(&format!("{name}-p95-ms"), millis(p95)),
    ]
}

/// The time to index `size` items and answer the first search, best of three.
fn ready(size: usize) -> Metric {
    let best = (0..3)
        .map(|_| {
            let start = Instant::now();
            let engine = corpus::engine(size);
            black_box(engine.search("t", LIMIT));
            start.elapsed()
        })
        .min()
        .unwrap_or(Duration::ZERO);
    Metric::ms("engine-ready-10k-ms", millis(best))
}

/// This process's resident memory, in bytes.
fn resident() -> Option<u64> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let pid = Pid::from_u32(std::process::id());
    let mut system = System::new().ok()?;
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing().with_memory(),
    );
    system.process(pid).map(sysinfo::Process::memory)
}

/// The memory an engine over `size` items takes: resident memory before building it and
/// after searching it once.
fn memory(size: usize) -> Option<Metric> {
    let before = resident()?;
    let engine = corpus::engine(size);
    black_box(engine.search("term", LIMIT));
    let after = resident()?;
    drop(engine);
    #[allow(clippy::cast_precision_loss, reason = "megabytes")]
    let megabytes = after.saturating_sub(before) as f64 / 1_048_576.0;
    Some(Metric::mb("engine-memory-100k-mb", megabytes))
}

/// Every engine measurement. `quick` takes fewer samples, for tests.
pub fn measure(quick: bool) -> Vec<Metric> {
    let rounds = if quick { 1 } else { 20 };
    let mut metrics = Vec::new();
    // Memory first, before other engines leave allocations behind.
    metrics.extend(memory(if quick { 10_000 } else { 100_000 }));
    metrics.push(ready(10_000));
    metrics.extend(keystrokes("search-keystroke-10k", 10_000, rounds));
    metrics.extend(keystrokes(
        "search-keystroke-100k",
        if quick { 20_000 } else { 100_000 },
        rounds.min(5),
    ));
    metrics
}
